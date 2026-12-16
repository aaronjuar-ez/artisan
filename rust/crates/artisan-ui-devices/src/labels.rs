//! Label placeholders of the extra devices (Python `QMC.device_name_subst`, `canvas.py`).
//!
//! A label is a Python format string over the four event type names and the mode: `{0}` to `{3}`
//! are the event types, `{4}` is the mode. Labels that fail to format, such as `t{FCS}`, are shown
//! as typed. This is a port of the function in `artisan-gui/src/extras.rs`, copied so that this
//! crate does not depend on the app.

/// Artisan's default event type names, used when a profile has no `etypes`.
pub const DEFAULT_ETYPES: [&str; 4] = ["Air", "Drum", "Damper", "Burner"];

/// What the placeholders stand for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LabelContext {
    /// The four event type names, `{0}` to `{3}`.
    pub etypes: [String; 4],
    /// The temperature mode, `{4}`: `C` or `F`.
    pub mode: String,
}

impl Default for LabelContext {
    fn default() -> Self {
        Self {
            etypes: DEFAULT_ETYPES.map(str::to_owned),
            mode: "C".to_owned(),
        }
    }
}

impl LabelContext {
    /// The label as the LCD and the legend show it.
    pub fn subst(&self, label: &str) -> String {
        device_name_subst(label, &self.etypes, &self.mode)
    }
}

/// Python `device_name.format(etypes[0], etypes[1], etypes[2], etypes[3], mode)`, returning the name
/// unchanged when the format fails (a stray brace, a name like `t{FCS}`, an index past 4). Format
/// specs and conversions (`{0:>5}`, `{0!r}`) are not interpreted; such names stay as they are.
pub fn device_name_subst(name: &str, etypes: &[String], mode: &str) -> String {
    let args: Vec<&str> = etypes.iter().map(String::as_str).take(4).chain([mode]).collect();
    let mut out = String::new();
    let mut chars = name.chars().peekable();
    let mut auto: Option<usize> = None;
    let mut manual = false;
    while let Some(ch) = chars.next() {
        match ch {
            '{' if chars.peek() == Some(&'{') => {
                chars.next();
                out.push('{');
            }
            '}' if chars.peek() == Some(&'}') => {
                chars.next();
                out.push('}');
            }
            '}' => return name.to_owned(),
            '{' => {
                let mut field = String::new();
                loop {
                    match chars.next() {
                        Some('}') => break,
                        Some(c) => field.push(c),
                        None => return name.to_owned(),
                    }
                }
                let index = if field.is_empty() {
                    if manual {
                        return name.to_owned();
                    }
                    let next = auto.map_or(0, |a| a + 1);
                    auto = Some(next);
                    next
                } else {
                    if auto.is_some() {
                        return name.to_owned();
                    }
                    manual = true;
                    match field.parse::<usize>() {
                        Ok(k) if field.bytes().all(|b| b.is_ascii_digit()) => k,
                        _ => return name.to_owned(),
                    }
                };
                match args.get(index) {
                    Some(a) => out.push_str(a),
                    None => return name.to_owned(),
                }
            }
            c => out.push(c),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn placeholders_follow_str_format() {
        let ctx = LabelContext::default();
        assert_eq!(ctx.subst("{0} %"), "Air %");
        assert_eq!(ctx.subst("{3}/{4}"), "Burner/C");
        assert_eq!(device_name_subst("{}-{}", &ctx.etypes, "F"), "Air-Drum");
        assert_eq!(ctx.subst("{{x}}"), "{x}");
        assert_eq!(ctx.subst("BT2"), "BT2");
        for name in ["t{FCS}", "{5}", "{}{1}", "a}b", "x{"] {
            assert_eq!(ctx.subst(name), name, "{name}");
        }
    }
}
