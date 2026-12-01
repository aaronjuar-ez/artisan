//! The QVariant payloads that Qt writes inside `@Variant(...)`, which are QDataStream
//! encoded (big endian, UTF-16 strings with byte-length prefixes).

/// The subset of `QVariant` types that Artisan settings use.
#[derive(Debug, Clone, PartialEq)]
pub enum Variant {
    /// A null `QVariant` (type 0, no payload). Written as `@Invalid()` at top level.
    Invalid,
    Bool(bool),
    Int(i32),
    UInt(u32),
    LongLong(i64),
    ULongLong(u64),
    Double(f64),
    /// `QString` (type 10).
    String(String),
    /// `QStringList` (type 11).
    StringList(Vec<String>),
    /// `QByteArray` (type 12).
    ByteArray(Vec<u8>),
    /// `QVariantList` (type 9).
    List(Vec<Variant>),
    /// `QVariantMap` (type 8). Qt keeps keys sorted by UTF-16 code units.
    Map(Vec<(String, Variant)>),
}

const T_INVALID: u32 = 0;
const T_BOOL: u32 = 1;
const T_INT: u32 = 2;
const T_UINT: u32 = 3;
const T_LONGLONG: u32 = 4;
const T_ULONGLONG: u32 = 5;
const T_DOUBLE: u32 = 6;
const T_VARIANTMAP: u32 = 8;
const T_VARIANTLIST: u32 = 9;
const T_STRING: u32 = 10;
const T_STRINGLIST: u32 = 11;
const T_BYTEARRAY: u32 = 12;

/// Orders strings the way `QString::operator<` does, by UTF-16 code unit.
pub fn utf16_cmp(a: &str, b: &str) -> std::cmp::Ordering {
    a.encode_utf16().cmp(b.encode_utf16())
}

fn push_qstring(out: &mut Vec<u8>, s: &str) {
    let units: Vec<u16> = s.encode_utf16().collect();
    out.extend_from_slice(&((units.len() * 2) as u32).to_be_bytes());
    for u in units {
        out.extend_from_slice(&u.to_be_bytes());
    }
}

/// Serialises a variant with its type id, as `QDataStream << QVariant` does.
pub fn encode(v: &Variant, out: &mut Vec<u8>) {
    match v {
        Variant::Invalid => {
            // Qt follows the null type id with a 0xFFFFFFFF marker.
            out.extend_from_slice(&T_INVALID.to_be_bytes());
            out.extend_from_slice(&u32::MAX.to_be_bytes());
        }
        Variant::Bool(b) => {
            out.extend_from_slice(&T_BOOL.to_be_bytes());
            out.push(u8::from(*b));
        }
        Variant::Int(i) => {
            out.extend_from_slice(&T_INT.to_be_bytes());
            out.extend_from_slice(&i.to_be_bytes());
        }
        Variant::UInt(i) => {
            out.extend_from_slice(&T_UINT.to_be_bytes());
            out.extend_from_slice(&i.to_be_bytes());
        }
        Variant::LongLong(i) => {
            out.extend_from_slice(&T_LONGLONG.to_be_bytes());
            out.extend_from_slice(&i.to_be_bytes());
        }
        Variant::ULongLong(i) => {
            out.extend_from_slice(&T_ULONGLONG.to_be_bytes());
            out.extend_from_slice(&i.to_be_bytes());
        }
        Variant::Double(d) => {
            out.extend_from_slice(&T_DOUBLE.to_be_bytes());
            out.extend_from_slice(&d.to_be_bytes());
        }
        Variant::String(s) => {
            out.extend_from_slice(&T_STRING.to_be_bytes());
            push_qstring(out, s);
        }
        Variant::StringList(items) => {
            out.extend_from_slice(&T_STRINGLIST.to_be_bytes());
            out.extend_from_slice(&(items.len() as u32).to_be_bytes());
            for s in items {
                push_qstring(out, s);
            }
        }
        Variant::ByteArray(bytes) => {
            out.extend_from_slice(&T_BYTEARRAY.to_be_bytes());
            out.extend_from_slice(&(bytes.len() as u32).to_be_bytes());
            out.extend_from_slice(bytes);
        }
        Variant::List(items) => {
            out.extend_from_slice(&T_VARIANTLIST.to_be_bytes());
            out.extend_from_slice(&(items.len() as u32).to_be_bytes());
            for item in items {
                encode(item, out);
            }
        }
        Variant::Map(entries) => {
            out.extend_from_slice(&T_VARIANTMAP.to_be_bytes());
            let mut sorted: Vec<&(String, Variant)> = entries.iter().collect();
            sorted.sort_by(|a, b| utf16_cmp(&a.0, &b.0));
            out.extend_from_slice(&(sorted.len() as u32).to_be_bytes());
            for (k, val) in sorted {
                push_qstring(out, k);
                encode(val, out);
            }
        }
    }
}

/// Serialises a variant to a standalone byte vector.
pub fn to_bytes(v: &Variant) -> Vec<u8> {
    let mut out = Vec::new();
    encode(v, &mut out);
    out
}

struct Reader<'a> {
    data: &'a [u8],
    pos: usize,
}

impl Reader<'_> {
    fn take(&mut self, n: usize) -> Option<&[u8]> {
        let end = self.pos.checked_add(n)?;
        let slice = self.data.get(self.pos..end)?;
        self.pos = end;
        Some(slice)
    }
    fn u32(&mut self) -> Option<u32> {
        Some(u32::from_be_bytes(self.take(4)?.try_into().ok()?))
    }
    fn u64(&mut self) -> Option<u64> {
        Some(u64::from_be_bytes(self.take(8)?.try_into().ok()?))
    }
    /// Reads a QString. The null marker (0xFFFFFFFF) reads as an empty string.
    fn qstring(&mut self) -> Option<String> {
        let len = self.u32()?;
        if len == u32::MAX {
            return Some(String::new());
        }
        let raw = self.take(len as usize)?;
        let units: Vec<u16> = raw
            .chunks_exact(2)
            .map(|c| u16::from_be_bytes([c[0], c[1]]))
            .collect();
        Some(String::from_utf16_lossy(&units))
    }
    fn variant(&mut self, depth: usize) -> Option<Variant> {
        if depth > 64 {
            return None;
        }
        let ty = self.u32()?;
        Some(match ty {
            T_INVALID => {
                if self.data.get(self.pos..self.pos + 4) == Some(&u32::MAX.to_be_bytes()[..]) {
                    self.pos += 4;
                }
                Variant::Invalid
            }
            T_BOOL => Variant::Bool(self.take(1)?[0] != 0),
            T_INT => Variant::Int(i32::from_be_bytes(self.take(4)?.try_into().ok()?)),
            T_UINT => Variant::UInt(self.u32()?),
            T_LONGLONG => Variant::LongLong(self.u64()? as i64),
            T_ULONGLONG => Variant::ULongLong(self.u64()?),
            T_DOUBLE => Variant::Double(f64::from_bits(self.u64()?)),
            T_STRING => Variant::String(self.qstring()?),
            T_STRINGLIST => {
                let n = self.u32()?;
                let mut items = Vec::new();
                for _ in 0..n {
                    items.push(self.qstring()?);
                }
                Variant::StringList(items)
            }
            T_BYTEARRAY => {
                let len = self.u32()?;
                if len == u32::MAX {
                    Variant::ByteArray(Vec::new())
                } else {
                    Variant::ByteArray(self.take(len as usize)?.to_vec())
                }
            }
            T_VARIANTLIST => {
                let n = self.u32()?;
                let mut items = Vec::new();
                for _ in 0..n {
                    items.push(self.variant(depth + 1)?);
                }
                Variant::List(items)
            }
            T_VARIANTMAP => {
                let n = self.u32()?;
                let mut entries = Vec::new();
                for _ in 0..n {
                    let k = self.qstring()?;
                    let val = self.variant(depth + 1)?;
                    entries.push((k, val));
                }
                Variant::Map(entries)
            }
            _ => return None,
        })
    }
}

/// Parses a complete payload. Returns `None` for an unsupported type id, truncated
/// data or trailing bytes. Callers then keep the original text.
pub fn decode(data: &[u8]) -> Option<Variant> {
    let mut r = Reader { data, pos: 0 };
    let v = r.variant(0)?;
    (r.pos == data.len()).then_some(v)
}
