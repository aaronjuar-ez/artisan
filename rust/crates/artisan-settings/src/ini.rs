//! Reads and writes Qt's `QSettings::IniFormat` text.
//!
//! Layout: keys before any section belong to `[General]`. Sections are written in
//! UTF-16 order, with a blank line between sections. Keys in each section are also in
//! UTF-16 order. A `/` in a key path becomes `\` in the file, so `a/b/c` is written as
//! `[a]` with the key `b\c`.

use crate::qfmt::{escape_key, unescape_key};
use crate::settings::Settings;
use crate::value::{format_value, parse_value, Value};
use crate::variant::utf16_cmp;

/// Trims ASCII whitespace only. Unicode spaces such as U+2028 are part of the value.
fn trim_ascii(s: &str) -> &str {
    s.trim_matches(|c: char| c.is_ascii_whitespace())
}

/// The section name that Qt uses for keys outside any group.
pub const ROOT_SECTION: &str = "General";

/// Parses INI text. Malformed lines are skipped, as Qt does. Invalid UTF-8 is replaced.
pub fn parse(bytes: &[u8]) -> Settings {
    let text = String::from_utf8_lossy(bytes);
    let lines: Vec<&str> = text.split('\n').map(|l| l.strip_suffix('\r').unwrap_or(l)).collect();
    let mut settings = Settings::new();
    let mut section = String::new();
    let mut i = 0;
    while i < lines.len() {
        let line = lines[i];
        i += 1;
        let t = trim_ascii(line);
        if t.is_empty() || t.starts_with(';') || t.starts_with('#') {
            continue;
        }
        if let Some(inner) = t.strip_prefix('[').and_then(|r| r.strip_suffix(']')) {
            let name = unescape_key(trim_ascii(inner));
            section = if name == ROOT_SECTION { String::new() } else { name };
            continue;
        }
        let Some(eq) = t.find('=') else { continue };
        let key_raw = trim_ascii(&t[..eq]);
        let mut value_raw = t[eq + 1..].to_string();
        // An odd number of trailing backslashes continues the value on the next line, as in Qt.
        while ends_with_continuation(&value_raw) && i < lines.len() {
            value_raw.pop();
            value_raw.push_str(lines[i]);
            i += 1;
        }
        let key = full_key(&section, key_raw);
        if key.is_empty() {
            continue;
        }
        settings.set_value(&key, parse_value(trim_ascii(&value_raw)));
    }
    settings
}

fn ends_with_continuation(s: &str) -> bool {
    s.bytes().rev().take_while(|b| *b == b'\\').count() % 2 == 1
}

/// Builds the full key path from a section and a raw key. `\` separates path segments.
fn full_key(section: &str, key_raw: &str) -> String {
    let rel = key_raw
        .split('\\')
        .map(unescape_key)
        .collect::<Vec<_>>()
        .join("/");
    if section.is_empty() {
        rel
    } else {
        format!("{section}/{rel}")
    }
}

/// Writes settings in Qt's IniFormat, as QSettings::sync() does.
pub fn write(settings: &Settings) -> Vec<u8> {
    // Group the entries into sections. The root section comes first, then named sections.
    let mut root: Vec<(String, &Value)> = Vec::new();
    let mut named: Vec<(String, Vec<(String, &Value)>)> = Vec::new();
    for (path, value) in settings.iter() {
        match path.split_once('/') {
            None => root.push((path.to_string(), value)),
            Some((sec, rel)) if sec == ROOT_SECTION => root.push((rel.to_string(), value)),
            Some((sec, rel)) => match named.iter_mut().find(|(name, _)| name == sec) {
                Some((_, entries)) => entries.push((rel.to_string(), value)),
                None => named.push((sec.to_string(), vec![(rel.to_string(), value)])),
            },
        }
    }
    named.sort_by(|a, b| utf16_cmp(&a.0, &b.0));

    let mut blocks: Vec<(String, Vec<(String, &Value)>)> = Vec::new();
    if !root.is_empty() {
        blocks.push((ROOT_SECTION.to_string(), root));
    }
    blocks.extend(named);

    let mut out = String::new();
    for (index, (section, mut entries)) in blocks.into_iter().enumerate() {
        if index > 0 {
            out.push('\n');
        }
        entries.sort_by(|a, b| utf16_cmp(&a.0, &b.0));
        out.push('[');
        out.push_str(&escape_key(&section));
        out.push_str("]\n");
        for (rel, value) in entries {
            let path = rel.split('/').map(escape_key).collect::<Vec<_>>().join("\\");
            out.push_str(&path);
            out.push('=');
            out.push_str(&format_value(value));
            out.push('\n');
        }
    }
    out.into_bytes()
}
