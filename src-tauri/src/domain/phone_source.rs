//! The `source_app` recorded for text sent from the TieZ phone app.
//!
//! Plain `mobile` when the phone doesn't say which phone it is, otherwise
//! `mobile:<name>`. The prefix keeps a phone named after an app (e.g. "Google
//! Chrome") from being shown with that app's icon, and lets the name travel
//! through sync without a new field: older versions just show the raw text.

pub const PHONE_SOURCE: &str = "mobile";
const PHONE_SOURCE_PREFIX: &str = "mobile:";
/// Longest name kept, in characters (a model name like "iPhone 15 Pro Max" fits).
pub const MAX_PHONE_NAME_CHARS: usize = 32;

/// Bidi controls and zero-width characters: invisible, and able to make a
/// name render as something else.
fn is_format_char(ch: char) -> bool {
    matches!(
        ch,
        '\u{00AD}'
            | '\u{061C}'
            | '\u{180E}'
            | '\u{200B}'..='\u{200F}'
            | '\u{202A}'..='\u{202E}'
            | '\u{2060}'..='\u{2069}'
            | '\u{FEFF}'
    )
}

/// The name as it may be shown: no control or invisible characters, inner
/// whitespace collapsed to single spaces, trimmed, at most
/// [`MAX_PHONE_NAME_CHARS`] characters. `None` when nothing is left.
pub fn sanitize_phone_name(raw: &str) -> Option<String> {
    let cleaned: String = raw
        .chars()
        .map(|ch| if ch.is_whitespace() || ch.is_control() { ' ' } else { ch })
        .filter(|ch| !is_format_char(*ch))
        .collect();
    let name: String = cleaned
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(MAX_PHONE_NAME_CHARS)
        .collect();
    let name = name.trim_end().to_string();
    (!name.is_empty()).then_some(name)
}

/// `mobile`, or `mobile:<name>` when the phone sent a usable name.
pub fn phone_source(name: Option<&str>) -> String {
    match name.and_then(sanitize_phone_name) {
        Some(name) => format!("{PHONE_SOURCE_PREFIX}{name}"),
        None => PHONE_SOURCE.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_name_is_plain_mobile() {
        assert_eq!(phone_source(None), "mobile");
        assert_eq!(phone_source(Some("")), "mobile");
        assert_eq!(phone_source(Some(" \t\n ")), "mobile");
        assert_eq!(phone_source(Some("\u{200B}\u{202E}")), "mobile");
    }

    #[test]
    fn name_is_namespaced_and_cleaned() {
        assert_eq!(phone_source(Some("  工作机 ")), "mobile:工作机");
        assert_eq!(phone_source(Some("iPhone\n15\u{0}  Pro")), "mobile:iPhone 15 Pro");
        // A right-to-left override can't flip how the name reads.
        assert_eq!(phone_source(Some("abc\u{202E}gpj.exe")), "mobile:abcgpj.exe");
        // An app name stays a phone: the prefix is what the icon lookup sees.
        assert_eq!(phone_source(Some("Google Chrome")), "mobile:Google Chrome");
    }

    #[test]
    fn long_names_are_capped_by_characters() {
        let long = "长".repeat(100);
        let source = phone_source(Some(&long));
        assert_eq!(source.chars().count(), "mobile:".len() + MAX_PHONE_NAME_CHARS);
        // Cutting at the cap doesn't leave a trailing space.
        let spaced = format!("{} b", "a".repeat(MAX_PHONE_NAME_CHARS - 1));
        assert_eq!(sanitize_phone_name(&spaced).unwrap(), "a".repeat(MAX_PHONE_NAME_CHARS - 1));
    }
}
