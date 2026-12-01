use pulldown_cmark::{Event, Options, Parser, Tag, TagEnd};
use std::ops::Range;

const PREFIX: &str = "djhx:attachment/sha256/";
const SOURCE_LIMIT: usize = 1024 * 1024;
const NODE_BUDGET: usize = 2048;
const EVENT_BUDGET: usize = 256 * 1024;

/// One renderable attachment occurrence in the original Markdown snapshot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImageReference {
    /// UTF-8 byte range of the entire image node in the original snapshot.
    pub source: Range<usize>,
    /// Lowercase SHA-256 hex digest, not an authorization token.
    pub digest: String,
    /// Parsed, plain-text alternative label; escape for the target renderer.
    pub alt: String,
    /// Optional width hint; do not use for decoding or allocating a buffer.
    pub width_hint: Option<u16>,
    /// Optional height hint; do not use for decoding or allocating a buffer.
    pub height_hint: Option<u16>,
}

/// Extraction failed before producing a complete set of references.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReferenceError {
    /// Source exceeds the note limit or parsing exceeds the derivation budget.
    BudgetExceeded,
}

/// Recognize images via Markdown nodes and then validate the normalized URI.
/// An error does not provide partial results. Callers must not treat it as an
/// empty set for indexing or deletion. This function does not authorize bytes.
pub fn image_references(source: &str) -> Result<Vec<ImageReference>, ReferenceError> {
    if source.len() > SOURCE_LIMIT {
        return Err(ReferenceError::BudgetExceeded);
    }
    let mut depth = 0usize;
    let mut current: Option<ImageReference> = None;
    let mut refs = Vec::new();
    let options = Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TASKLISTS;
    for (i, (event, span)) in Parser::new_ext(source, options)
        .into_offset_iter()
        .enumerate()
    {
        if i == EVENT_BUDGET {
            return Err(ReferenceError::BudgetExceeded);
        }
        match event {
            Event::Start(Tag::Image { dest_url, .. }) => {
                if depth == 0 {
                    current =
                        parse_destination(&dest_url).map(|(digest, width_hint, height_hint)| {
                            ImageReference {
                                source: span,
                                digest: digest.into(),
                                alt: String::new(),
                                width_hint,
                                height_hint,
                            }
                        });
                }
                // A nested image is a label inside its containing image's alt,
                // not an independently rendered node (even if the outer URI is invalid).
                depth += 1;
            }
            Event::End(TagEnd::Image) => {
                depth -= 1;
                if depth == 0
                    && let Some(reference) = current.take()
                {
                    if refs.len() == NODE_BUDGET {
                        return Err(ReferenceError::BudgetExceeded);
                    }
                    refs.push(reference);
                }
            }
            Event::Text(text) | Event::Code(text) | Event::InlineHtml(text) => {
                if let Some(reference) = current.as_mut() {
                    reference.alt.push_str(&text);
                }
            }
            Event::SoftBreak | Event::HardBreak => {
                if let Some(reference) = current.as_mut() {
                    reference.alt.push(' ');
                }
            }
            _ => {}
        }
    }
    Ok(refs)
}

fn parse_destination(dest: &str) -> Option<(&str, Option<u16>, Option<u16>)> {
    let suffix = dest.strip_prefix(PREFIX)?;
    let (digest, query) = match suffix.split_once('?') {
        Some((digest, query)) => (digest, Some(query)),
        None => (suffix, None),
    };
    if digest.len() != 64
        || !digest
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    {
        return None;
    }
    let mut width = None;
    let mut height = None;
    let mut seen_width = false;
    let mut seen_height = false;
    if let Some(query) = query {
        for param in query.split('&') {
            let (key, value) = param.split_once('=')?;
            if key.is_empty()
                || !key
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
                || !value
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"._~-".contains(&b))
            {
                return None;
            }
            match key {
                "w" if !seen_width => {
                    seen_width = true;
                    width = dimension(value);
                }
                "h" if !seen_height => {
                    seen_height = true;
                    height = dimension(value);
                }
                _ => {}
            }
        }
    }
    Some((digest, width, height))
}

fn dimension(value: &str) -> Option<u16> {
    if !value.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    value.parse().ok().filter(|&n| n > 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    const DIGEST: &str = "abcd0000abcd0000abcd0000abcd0000abcd0000abcd0000abcd0000abcd0000";

    #[test]
    fn markdown_offsets_distinguish_identical_nodes_and_reference_blocks() {
        let node = format!("![中**文**😀](djhx&#58;attachment/sha256/{DIGEST}?h=4&amp;w=2)");
        let text = format!(
            "标题 😀\r\n\r\n> {node} {node}\r\n> ![前\r\n> 后][ref]\r\n\r\n[ref]: djhx\\:attachment/sha256/{DIGEST}\r\n"
        );
        let refs = image_references(&text).unwrap();
        assert_eq!(refs.len(), 3);
        assert!(refs.iter().all(|r| r.digest == DIGEST));
        let starts: Vec<_> = text.match_indices(&node).map(|(i, _)| i).collect();
        for (r, start) in refs.iter().zip(starts) {
            assert_eq!(r.source, start..start + node.len());
            assert_eq!(r.alt, "中文😀");
            assert_eq!((r.width_hint, r.height_hint), (Some(2), Some(4)));
        }
        assert_eq!(refs[2].alt, "前 后");
        assert_eq!(&text[refs[2].source.clone()], "![前\r\n> 后][ref]");
    }

    #[test]
    fn invalid_and_non_image_destinations_do_not_register() {
        let valid = format!("{PREFIX}{DIGEST}");
        let mut text = format!(
            "[link]({valid})\n\n`![code]({valid})`\n\n```\n![fence]({valid})\n```\n\n<img src=\"{valid}\">\n\n![![nested]({valid})](https://example.invalid/)\n\n"
        );
        for suffix in [
            "0",
            "/x",
            "?",
            "?h=%31",
            "?h=1#t",
            "?=-",
            "?A=b",
            "?x=y&&w=1",
            "?x=y=z",
        ] {
            text.push_str(&format!("![invalid]({valid}{suffix})\n"));
        }
        text.push_str(&format!("![invalid]({PREFIX}{})", DIGEST.to_uppercase()));
        assert!(image_references(&text).unwrap().is_empty());
    }

    #[test]
    fn first_hint_wins_even_if_invalid_and_limit_never_returns_partial() {
        let (digest, width, height) =
            parse_destination(&format!("{PREFIX}{DIGEST}?w=0&w=4&h=65535&extra=_~."))
                .map(|(d, w, h)| (d.to_owned(), w, h))
                .unwrap();
        assert_eq!(
            (digest.as_str(), width, height),
            (DIGEST, None, Some(65535))
        );
        let node = format!("![]({PREFIX}{DIGEST}) ");
        assert_eq!(
            image_references(&node.repeat(NODE_BUDGET)).unwrap().len(),
            NODE_BUDGET
        );
        assert_eq!(
            image_references(&node.repeat(NODE_BUDGET + 1)),
            Err(ReferenceError::BudgetExceeded)
        );
        assert_eq!(
            image_references(&"x".repeat(SOURCE_LIMIT + 1)),
            Err(ReferenceError::BudgetExceeded)
        );
    }
}
