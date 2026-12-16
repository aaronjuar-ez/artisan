//! Static port of the rewriting pass in Artisan's eval_math_expression.
//!
//! The pass rewrites series references such as `Y1[-2]`, `Y1{CHARGE}`,
//! `R2[+5]`, `t[-3]`, `B1[+1]`, `E2`, `P1`, `F1`, `T1` into identifiers and
//! records, for every identifier, the operation that produces its value at
//! evaluation time. Everything here is independent of the data; only the
//! values depend on the Context.

use crate::parse::{parse_body, ParseError, PH_END, PH_START};
use crate::value::V;

#[derive(Debug, Clone)]
pub(crate) enum Src {
    /// `x`: the realtime value or -1.
    X,
    /// `k`: plot scale factor.
    K,
    /// `o`: plot offset.
    O,
    Const(V),
    /// `E<n>`: special event value (n is 0-based).
    E(i64),
    /// `F<n>`: plotter stack value.
    F(usize),
    /// `T<n>`: channel tare value.
    Tare(usize),
    /// `P<n>` without shift: plotter equation result.
    PPlain(i64),
    /// `t` without index: elapsed time minus offset.
    TPlain,
    /// `t[..]` / `b[..]`: time-shifted absolute time.
    TShift { bg: bool, minus: bool, n: i64 },
    /// `t{..}` / `b{..}`: absolute-index time.
    TAbs { bg: bool, body: Option<crate::parse::Node> },
    /// `Y<n>[..]`
    YShift { nint: i64, minus: bool, first: i64, second: Option<i64> },
    /// `Y<n>{..}`
    YAbs { nint: i64, body: Option<crate::parse::Node> },
    /// `R<n>` / `RB<n>` without shift.
    RPlain { bg: bool, nint: i64 },
    RShift { bg: bool, nint: i64, minus: bool, n: i64 },
    RAbs { bg: bool, nint: i64, body: Option<crate::parse::Node> },
    /// `B<n>` without shift.
    BPlain { nint: i64 },
    BShift { nint: i64, minus: bool, n: i64 },
    BAbs { nint: i64, body: Option<crate::parse::Node> },
}

#[derive(Debug, Clone)]
pub(crate) enum ScanOp {
    /// Assignment `mathdictionary[key] = src`, optionally only if absent.
    /// `skip` means a failure only drops this assignment (Python's local try).
    Set { key: String, src: Src, if_absent: bool, skip: bool },
    /// Rewritten series identifier, inserted after the scan. `names[0]` is the
    /// name used when a background is loaded, `names[1]` without background.
    Ts { names: [String; 2], src: Src },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Piece {
    Lit(char),
    Ts(usize),
}

pub(crate) struct Scan {
    pub ops: Vec<ScanOp>,
    /// `Y<n>` identifiers without shift/index, in scan order (values post-scan).
    pub yvals: Vec<String>,
    pub pieces: Vec<Piece>,
}

struct Sc {
    cur: Vec<char>,
    /// For each char of `cur`: (op index, offset) if it belongs to a rewritten name.
    own: Vec<Option<(usize, usize)>>,
    ops: Vec<ScanOp>,
    yvals: Vec<String>,
    mlen: usize,
}

fn fail(msg: &str) -> ParseError {
    ParseError::Syntax(msg.to_string())
}

fn dig(c: char) -> Result<i64, ParseError> {
    c.to_digit(10).map(i64::from).ok_or_else(|| fail("expected digit"))
}

fn literal(body: &str) -> String {
    body.chars()
        .map(|c| match c {
            '+' => 'p',
            '-' => 'm',
            '*' => 'm',
            '/' => 'd',
            '(' => 'o',
            ')' => 'c',
            other => other,
        })
        .collect()
}

fn body_of(s: &str) -> String {
    s.chars().take(300).collect()
}

impl Sc {
    fn at(&self, j: usize) -> Result<char, ParseError> {
        self.cur.get(j).copied().ok_or_else(|| fail("index out of range"))
    }

    fn sub(&self, a: usize, b: usize) -> String {
        let b = b.min(self.cur.len());
        if a >= b {
            return String::new();
        }
        self.cur[a..b].iter().collect()
    }

    fn find_close(&self, from: usize) -> Option<usize> {
        (from..self.cur.len()).find(|&j| self.cur[j] == '}')
    }

    /// Python: name.join((cur[:a], cur[b:])), with op ownership tracking.
    fn replace(&mut self, a: usize, b: usize, name: &str, op: usize) {
        let a = a.min(self.cur.len());
        let b = b.min(self.cur.len());
        let mut nc: Vec<char> = self.cur[..a].to_vec();
        let mut no: Vec<Option<(usize, usize)>> = self.own[..a].to_vec();
        for (off, ch) in name.chars().enumerate() {
            nc.push(ch);
            no.push(Some((op, off)));
        }
        nc.extend_from_slice(&self.cur[b..]);
        no.extend_from_slice(&self.own[b..]);
        self.cur = nc;
        self.own = no;
    }

    /// Removes one char at j (Python: cur[:j] + cur[j+1:]).
    fn remove_at(&mut self, j: usize) {
        if j < self.cur.len() {
            self.cur.remove(j);
            self.own.remove(j);
        }
    }

    fn push_op(&mut self, op: ScanOp) -> usize {
        self.ops.push(op);
        self.ops.len() - 1
    }

    fn ts(&mut self, names: [String; 2], src: Src) -> usize {
        self.push_op(ScanOp::Ts { names, src })
    }

    fn set(&mut self, key: String, src: Src, if_absent: bool, skip: bool) {
        self.push_op(ScanOp::Set { key, src, if_absent, skip });
    }

    fn y_branch(&mut self, i: usize) -> Result<(), ParseError> {
        let (offset, nint) = if i + 2 < self.mlen && self.at(i + 2)?.is_ascii_digit() {
            (1usize, dig(self.at(i + 1)?)? * 10 + dig(self.at(i + 2)?)?)
        } else {
            (0usize, dig(self.at(i + 1)?)?)
        };
        if i + 5 + offset < self.mlen && self.at(i + 2 + offset)? == '[' {
            let first = dig(self.at(i + offset + 4)?)?;
            let sign = self.at(i + offset + 3)?;
            let mut sec = String::new();
            let mut second = None;
            if self.at(i + offset + 5)?.is_ascii_digit() {
                let d = self.at(i + offset + 5)?;
                sec.push(d);
                self.remove_at(i + offset + 5);
                second = Some(dig(d)?);
            }
            let minus = sign == '-';
            let ev = if minus { '0' } else { '1' };
            let digits = self.sub(i + 1, i + 2 + offset);
            let shift_digit = self.at(i + offset + 4)?;
            let name = format!("Y{digits}{ev}{ev}{shift_digit}{sec}{ev}");
            let op = self.ts([name.clone(), name.clone()], Src::YShift { nint, minus, first, second });
            self.replace(i, i + offset + 6, &name, op);
        } else if i + 4 + offset < self.mlen && self.at(i + offset + 2)? == '{' && self.find_close(i + offset + 3).is_some() {
            if offset == 1 {
                // Python builds an identifier containing '{': always a syntax error.
                return Err(ParseError::Syntax("brace index on a two-digit series".into()));
            }
            let end = self.find_close(i + offset + 3).unwrap_or(i);
            let body = self.sub(i + 3, end);
            let name = format!("Y{}u{}u", self.at(i + 1)?, literal(&body));
            let op = self.ts([name.clone(), name.clone()], Src::YAbs { nint, body: parse_body(&body_of(&body)) });
            self.replace(i, end + 1, &name, op);
        } else if i + 2 < self.mlen && self.at(i + 2)?.is_ascii_digit() {
            self.yvals.push(format!("{}{}", self.at(i + 1)?, self.at(i + 2)?));
        } else {
            self.yvals.push(self.at(i + 1)?.to_string());
        }
        Ok(())
    }

    fn r_branch(&mut self, i: usize) -> Result<(), ParseError> {
        if i + 1 >= self.mlen {
            return Ok(());
        }
        let (k, c) = if self.at(i + 1)? == 'B' { (1usize, "RB") } else { (0usize, "R") };
        if !self.at(i + k + 1)?.is_ascii_digit() {
            return Ok(());
        }
        let nint = dig(self.at(i + k + 1)?)?;
        if i + k + 5 < self.mlen && self.at(i + k + 2)? == '[' {
            let mut n = dig(self.at(i + k + 4)?)?;
            let sign = self.at(i + k + 3)?;
            let mut sec = String::new();
            if self.at(i + k + 5)?.is_ascii_digit() {
                let d = self.at(i + k + 5)?;
                sec.push(d);
                self.remove_at(i + k + 5);
                n = 10 * n + dig(d)?;
            }
            let minus = sign == '-';
            let ev = if minus { '0' } else { '1' };
            let name = format!("{c}{}{ev}{ev}{}{sec}{ev}", self.at(i + k + 1)?, self.at(i + k + 4)?);
            let bg = k == 1;
            let op = self.ts([name.clone(), name.clone()], Src::RShift { bg, nint, minus, n });
            self.replace(i, i + k + 6, &name, op);
        } else if i + k + 5 < self.mlen && self.at(i + k + 2)? == '{' && self.find_close(i + k + 3).is_some() {
            let end = self.find_close(i + k + 3).unwrap_or(i);
            let body = self.sub(i + k + 3, end);
            let name = format!("{c}{}z{}z", self.at(i + 1)?, literal(&body));
            let op = self.ts(
                [name.clone(), name.clone()],
                Src::RAbs { bg: k == 1, nint, body: parse_body(&body_of(&body)) },
            );
            self.replace(i, end + 1, &name, op);
        } else if self.at(i + k + 1)? == '1' || self.at(i + k + 1)? == '2' {
            let n = dig(self.at(i + k + 1)?)?;
            let key = format!("{c}{n}");
            self.set(key, Src::RPlain { bg: k == 1, nint: n }, false, true);
        }
        Ok(())
    }

    fn t_branch(&mut self, i: usize) -> Result<(), ParseError> {
        let c = self.at(i)?;
        if i + 4 < self.mlen && self.at(i + 1)? == '[' {
            let mut n = dig(self.at(i + 3)?)?;
            let sign = self.at(i + 2)?;
            let mut sec = String::new();
            if self.at(i + 4)?.is_ascii_digit() {
                let d = self.at(i + 4)?;
                sec.push(d);
                self.remove_at(i + 4);
                n = 10 * n + dig(d)?;
            }
            let minus = sign == '-';
            let ev = if minus { '0' } else { '1' };
            let name = format!("{c}{ev}{ev}{}{sec}{ev}", self.at(i + 3)?);
            let op = self.ts([name.clone(), name.clone()], Src::TShift { bg: c == 'b', minus, n });
            self.replace(i, i + 5, &name, op);
        } else if i + 3 < self.mlen && self.at(i + 1)? == '{' && self.find_close(i + 2).is_some() {
            let end = self.find_close(i + 2).unwrap_or(i);
            let mut body = self.sub(i + 2, end);
            if c == 'b' {
                body = format!("b{body}");
            }
            let name = format!("{c}q{}q", literal(&body));
            let op = self.ts(
                [name.clone(), name.clone()],
                Src::TAbs { bg: c == 'b', body: parse_body(&body_of(&body)) },
            );
            self.replace(i, end + 1, &name, op);
        } else if c == 't' {
            self.set("t".into(), Src::TPlain, true, false);
        }
        Ok(())
    }

    fn p_branch(&mut self, i: usize) -> Result<(), ParseError> {
        let nint = dig(self.at(i + 1)?)?;
        if i + 5 < self.mlen && self.at(i + 2)? == '[' && self.at(i + 5)? == ']' {
            dig(self.at(i + 4)?)?;
            let name = format!("P{}11{}1", self.at(i + 1)?, self.at(i + 4)?);
            let op = self.ts([name.clone(), name.clone()], Src::Const(V::Int(-1000)));
            self.replace(i, i + 6, &name, op);
        } else {
            self.set(format!("P{}", self.at(i + 1)?), Src::PPlain(nint), true, false);
        }
        Ok(())
    }

    fn b_branch(&mut self, i: usize) -> Result<(), ParseError> {
        if i + 1 >= self.mlen {
            return Ok(());
        }
        if !self.at(i + 1)?.is_ascii_digit() {
            return Ok(());
        }
        let nint = dig(self.at(i + 1)?)?;
        if nint != 1 && nint != 2 {
            return Err(ParseError::Unsupported("background curves other than B1/B2".into()));
        }
        if i + 5 < self.mlen && self.at(i + 2)? == '[' {
            let mut n = dig(self.at(i + 4)?)?;
            let sign = self.at(i + 3)?;
            let mut sec = String::new();
            if self.at(i + 5)?.is_ascii_digit() {
                let d = self.at(i + 5)?;
                sec.push(d);
                self.remove_at(i + 5);
                n = 10 * n + dig(d)?;
            }
            let minus = sign == '-';
            let ev_bg = if minus { '0' } else { '1' };
            let shift_digit = self.at(i + 4)?;
            let d = self.at(i + 1)?;
            let name_bg = format!("B{d}{ev_bg}{ev_bg}{shift_digit}{sec}{ev_bg}");
            let name_nobg = format!("B{d}00{shift_digit}{sec}0");
            let op = self.ts([name_bg.clone(), name_nobg], Src::BShift { nint, minus, n });
            self.replace(i, i + 6, &name_bg, op);
        } else if i + 5 < self.mlen && self.at(i + 2)? == '{' && self.find_close(i + 3).is_some() {
            let end = self.find_close(i + 3).unwrap_or(i);
            let body = self.sub(i + 3, end);
            let name = format!("B{}z{}z", self.at(i + 1)?, literal(&body));
            let op = self.ts([name.clone(), name.clone()], Src::BAbs { nint, body: parse_body(&body_of(&body)) });
            self.replace(i, end + 1, &name, op);
        } else {
            self.set(format!("B{}", self.at(i + 1)?), Src::BPlain { nint }, false, false);
        }
        Ok(())
    }

    fn e_branch(&mut self, i: usize) -> Result<(), ParseError> {
        let d = self.at(i + 1)?;
        let nint = dig(d)? - 1;
        self.set(format!("E{d}"), Src::E(nint), true, false);
        Ok(())
    }

    fn f_branch(&mut self, i: usize) -> Result<(), ParseError> {
        let d = self.at(i + 1)?;
        let nint = dig(d)? as usize;
        self.set(format!("F{d}"), Src::F(nint), true, false);
        Ok(())
    }

    fn tare_branch(&mut self, i: usize) -> Result<(), ParseError> {
        let (nint, key) = if i + 2 < self.mlen && self.at(i + 2)?.is_ascii_digit() {
            (dig(self.at(i + 1)?)? * 10 + dig(self.at(i + 2)?)? - 1, format!("T{}{}", self.at(i + 1)?, self.at(i + 2)?))
        } else if self.at(i + 1)?.is_ascii_digit() {
            (dig(self.at(i + 1)?)? - 1, format!("T{}", self.at(i + 1)?))
        } else {
            return Ok(());
        };
        if nint != -1 && nint >= 0 {
            self.set(key, Src::Tare(nint as usize), false, false);
        }
        Ok(())
    }

    fn run(&mut self) -> Result<(), ParseError> {
        for i in 0..self.mlen {
            let c = self.at(i)?;
            if c == 'Y' && i + 1 < self.mlen && self.at(i + 1)?.is_ascii_digit() {
                self.y_branch(i)?;
            } else if c == 'x' {
                self.set("x".into(), Src::X, true, false);
            } else if c == 'k' {
                self.set("k".into(), Src::K, true, false);
            } else if c == 'o' {
                self.set("o".into(), Src::O, true, false);
            } else if c == 'R' {
                self.r_branch(i)?;
            } else if c == 'E' && i + 1 < self.mlen && self.at(i + 1)?.is_ascii_digit() {
                self.e_branch(i)?;
            } else if c == 't' || c == 'b' {
                self.t_branch(i)?;
            } else if c == 'P' && i + 1 < self.mlen && self.at(i + 1)?.is_ascii_digit() {
                self.p_branch(i)?;
            } else if c == 'B' {
                self.b_branch(i)?;
            } else if c == 'F' && i + 1 < self.mlen && self.at(i + 1)?.is_ascii_digit() {
                self.f_branch(i)?;
            } else if c == 'T' && i + 1 < self.mlen {
                self.tare_branch(i)?;
            }
        }
        Ok(())
    }
}

/// Rewrites `src` and records the operations. The result is data independent.
pub(crate) fn scan(src: &str) -> Result<Scan, ParseError> {
    let cur: Vec<char> = src.chars().collect();
    let own = vec![None; cur.len()];
    let mlen = cur.len();
    let mut sc = Sc { cur, own, ops: Vec::new(), yvals: Vec::new(), mlen };
    sc.run()?;
    let mut pieces = Vec::with_capacity(sc.cur.len());
    let mut j = 0;
    while j < sc.cur.len() {
        match sc.own[j] {
            Some((op, 0)) => {
                let len = match &sc.ops[op] {
                    ScanOp::Ts { names, .. } => names[0].chars().count(),
                    ScanOp::Set { .. } => 0,
                };
                pieces.push(Piece::Ts(op));
                j += len.max(1);
            }
            _ => {
                pieces.push(Piece::Lit(sc.cur[j]));
                j += 1;
            }
        }
    }
    let _ = (PH_START, PH_END);
    Ok(Scan { ops: sc.ops, yvals: sc.yvals, pieces })
}
