//! Line endings.
//!
//! Project files may use CRLF (Windows editors, git's `autocrlf`), but the
//! TOML library we edit with turns CRLF into LF when it parses, so a file we
//! rewrote used to come back with every line changed. The rule here: work on
//! LF internally, remember each file's own style, and write that style back.
//! A file that mixes the two is written in the style most of its lines use;
//! a new file follows the Project's manifest.

use std::borrow::Cow;
use std::collections::BTreeMap;

/// How a file ends its lines.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Eol {
    #[default]
    Lf,
    CrLf,
}

/// The style most of `text`'s lines use (LF when there are no line breaks or
/// the two are equally common).
pub fn detect(text: &str) -> Eol {
    let crlf = text.matches("\r\n").count();
    let lf = text.matches('\n').count() - crlf;
    if crlf > lf {
        Eol::CrLf
    } else {
        Eol::Lf
    }
}

/// `text` with every CRLF turned into LF.
pub fn normalize(text: &str) -> Cow<'_, str> {
    if text.contains("\r\n") {
        Cow::Owned(text.replace("\r\n", "\n"))
    } else {
        Cow::Borrowed(text)
    }
}

/// `text` (LF internally) as it is written to disk in style `eol`.
pub fn encode(text: &str, eol: Eol) -> String {
    match eol {
        Eol::Lf => text.to_string(),
        Eol::CrLf => normalize(text).replace('\n', "\r\n"),
    }
}

/// Normalise every text in place, returning each file's own style.
pub fn normalize_all(texts: &mut BTreeMap<String, String>) -> BTreeMap<String, Eol> {
    let mut styles = BTreeMap::new();
    for (path, text) in texts.iter_mut() {
        styles.insert(path.clone(), detect(text));
        if let Cow::Owned(n) = normalize(text) {
            *text = n;
        }
    }
    styles
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_the_dominant_style() {
        assert_eq!(detect("a\r\nb\r\n"), Eol::CrLf);
        assert_eq!(detect("a\nb\n"), Eol::Lf);
        assert_eq!(detect("a\r\nb\r\nc\n"), Eol::CrLf);
        assert_eq!(detect("a\nb\nc\r\n"), Eol::Lf);
        assert_eq!(detect("no line break"), Eol::Lf);
        assert_eq!(detect(""), Eol::Lf);
        assert_eq!(detect("a\r\nb\n"), Eol::Lf, "a tie is LF");
    }

    #[test]
    fn encode_after_normalize_is_the_identity_for_a_consistent_file() {
        for text in ["a\r\n\r\nb\r\n", "a\n\nb\n", "", "x"] {
            let style = detect(text);
            assert_eq!(encode(&normalize(text), style), text);
        }
    }

    #[test]
    fn a_mixed_file_comes_back_in_one_style() {
        let text = "a\r\nb\r\nc\n";
        assert_eq!(encode(&normalize(text), detect(text)), "a\r\nb\r\nc\r\n");
    }

    #[test]
    fn encode_never_doubles_a_carriage_return() {
        assert_eq!(encode("a\r\nb\n", Eol::CrLf), "a\r\nb\r\n");
    }

    #[test]
    fn a_lone_carriage_return_is_left_alone() {
        assert_eq!(normalize("a\rb").as_ref(), "a\rb");
    }
}
