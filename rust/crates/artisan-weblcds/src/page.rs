//! Renders the WebLCD page from the embedded template.

use crate::server::LcdStyle;

const TEMPLATE: &str = include_str!("../assets/weblcds.html");

/// Fills the template for one server configuration.
///
/// The `none_symbol` is inserted as HTML (it is an app-provided fragment such
/// as `&nbsp;--`). Paths and colours must already be validated by the caller.
#[must_use]
pub fn render_page(style: &LcdStyle) -> String {
    let hidden = |show: bool| if show { "" } else { "hidden" };
    fill(
        TEMPLATE,
        &[
            ("websocket_path", style.websocket_path.as_str()),
            ("none_symbol", style.none_symbol.as_str()),
            ("time_color", style.time_color.as_str()),
            ("time_background", style.time_background.as_str()),
            ("et_color", style.et_color.as_str()),
            ("et_background", style.et_background.as_str()),
            ("bt_color", style.bt_color.as_str()),
            ("bt_background", style.bt_background.as_str()),
            ("et_hidden", hidden(style.show_et)),
            ("bt_hidden", hidden(style.show_bt)),
        ],
    )
}

/// Replaces each `{{key}}` in one pass, so substituted text is never scanned
/// again. Unknown keys are left in place.
fn fill(template: &str, values: &[(&str, &str)]) -> String {
    let mut out = String::with_capacity(template.len());
    let mut rest = template;
    while let Some(start) = rest.find("{{") {
        out.push_str(&rest[..start]);
        let after = &rest[start + 2..];
        let Some(end) = after.find("}}") else {
            out.push_str(&rest[start..]);
            return out;
        };
        let key = &after[..end];
        match values.iter().find(|(k, _)| *k == key) {
            Some((_, value)) => out.push_str(value),
            None => {
                out.push_str("{{");
                out.push_str(key);
                out.push_str("}}");
            }
        }
        rest = &after[end + 2..];
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fill_substitutes_once_and_keeps_unknown_keys() {
        let out = fill("a {{x}} b {{y}} {{z}}", &[("x", "{{y}}"), ("y", "Y")]);
        assert_eq!(out, "a {{y}} b Y {{z}}");
    }

    #[test]
    fn fill_handles_unclosed_placeholder() {
        assert_eq!(fill("tail {{open", &[]), "tail {{open");
    }

    #[test]
    fn default_page_has_no_unresolved_placeholders() {
        let page = render_page(&LcdStyle::default());
        assert!(!page.contains("{{"), "unresolved placeholder in page");
        assert!(page.contains(r#"WEBSOCKET_PATH = "/websocket""#));
        assert!(page.contains("&nbsp;--"));
    }

    #[test]
    fn hidden_flags_follow_style() {
        let style = LcdStyle { show_bt: false, ..LcdStyle::default() };
        let page = render_page(&style);
        assert!(page.contains(r#"id="cell-bt" hidden>"#));
        assert!(page.contains(r#"id="cell-et" >"#));
    }
}
