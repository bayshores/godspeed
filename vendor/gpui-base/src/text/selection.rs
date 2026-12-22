// Modified for godspeed: a double-click takes a whole word in any script (NOTICE-MODIFICATIONS.md).
use std::ops::Range;

/// Modified for godspeed: the word at `offset`, by the rule a text field uses. A place past the end
/// means the last word.
pub(crate) fn word_range_at(text: &str, offset: usize) -> Option<Range<usize>> {
    let (last, _) = text.char_indices().next_back()?;
    crate::text_boundary::word_range_at(text, offset.min(last))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_word_range_at() {
        let text =
            "test text\nabcde 中文🎉 test\nhello[()]\ntest_connector ____\nRope\nrök\ngrande île";
        let tests = [
            (0, Some("test")),
            (4, Some(" ")),
            (10, Some("abcde")),
            (15, Some(" ")),
            (16, Some("中")),
            (19, Some("文")),
            (22, Some("🎉")),
            (27, Some("test")),
            (37, Some("[")),
            (38, Some("(")),
            (39, Some(")")),
            (40, Some("]")),
            (42, Some("test_connector")),
            (56, Some(" ")),
            (57, Some("____")),
            (62, Some("Rope")),
            (67, Some("rök")),
            (79, Some("île")),
            (usize::MAX, Some("île")),
        ];

        for (offset, expected) in tests {
            let actual = word_range_at(text, offset).map(|range| text[range].to_string());
            assert_eq!(actual.as_deref(), expected, "offset {offset}");
        }
    }
}
