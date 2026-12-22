// Modified for godspeed: a double-click takes a whole word in any script (NOTICE-MODIFICATIONS.md).
use std::ops::Range;

use unicode_segmentation::UnicodeSegmentation as _;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CharacterKind {
    Word,
    Whitespace,
    Newline,
    Other,
}

impl From<char> for CharacterKind {
    fn from(character: char) -> Self {
        // Modified for godspeed: letters and digits of every script that puts spaces between its
        // words. The signs of a sum such as 3×4 stay with its numbers.
        if matches!(character, '_' | '×' | '÷')
            || (character.is_alphanumeric() && !is_written_without_spaces(character))
        {
            Self::Word
        } else if matches!(character, '\n' | '\r') {
            Self::Newline
        } else if character.is_whitespace() {
            Self::Whitespace
        } else {
            Self::Other
        }
    }
}

/// Modified for godspeed: whether `character` is from a script with no spaces between its words
/// (Chinese, Japanese, Thai, Lao, Khmer and Burmese), where only a dictionary could find a word.
fn is_written_without_spaces(character: char) -> bool {
    matches!(character,
        // Thai and Lao, Burmese, Khmer.
        '\u{0E00}'..='\u{0EFF}' | '\u{1000}'..='\u{109F}' | '\u{1780}'..='\u{17FF}'
        // Kana and Bopomofo, up to Hangul's parts, then Chinese characters after them.
        | '\u{2E80}'..='\u{312F}' | '\u{3190}'..='\u{9FFF}'
        // More Burmese letters.
        | '\u{A9E0}'..='\u{A9FF}' | '\u{AA60}'..='\u{AA7F}'
        // Other forms of Chinese characters, half-width kana, the rarer kana and characters.
        | '\u{F900}'..='\u{FAFF}' | '\u{FF66}'..='\u{FF9F}'
        | '\u{1AFF0}'..='\u{1B16F}' | '\u{20000}'..='\u{3FFFF}')
}

/// Modified for godspeed: the range goes by whole signs, so a vowel sign or an accent stays in its
/// word, and a flag, a joined emoji or a Thai letter with its marks is taken whole.
pub(crate) fn word_range_from_chars(
    offset: usize,
    character: char,
    previous: impl Iterator<Item = char>,
    following: impl Iterator<Item = char>,
) -> Range<usize> {
    if CharacterKind::from(character) == CharacterKind::Newline {
        return offset..offset + character.len_utf8();
    }
    let mut before: Vec<char> = previous.take(128).collect();
    before.reverse();
    let mut nearby: String = before.into_iter().collect();
    let clicked_at = nearby.len();
    nearby.push(character);
    nearby.extend(following.take(128));

    // A sign is what its first character is: the marks after it only change how it looks.
    let signs: Vec<(usize, CharacterKind)> = nearby
        .grapheme_indices(true)
        .filter_map(|(ix, sign)| Some((ix, CharacterKind::from(sign.chars().next()?))))
        .collect();
    let clicked = signs
        .partition_point(|(ix, _)| *ix <= clicked_at)
        .saturating_sub(1);
    let kind = signs[clicked].1;
    let joins = |(_, other): &&(usize, CharacterKind)| {
        matches!(kind, CharacterKind::Word | CharacterKind::Whitespace) && *other == kind
    };
    let first = clicked - signs[..clicked].iter().rev().take_while(joins).count();
    let after = clicked + 1 + signs[clicked + 1..].iter().take_while(joins).count();
    let end = signs.get(after).map_or(nearby.len(), |(ix, _)| *ix);
    let nearby_start = offset - clicked_at;
    nearby_start + signs[first].0..nearby_start + end
}

pub(crate) fn word_range_at(text: &str, offset: usize) -> Option<Range<usize>> {
    let offset = clip_offset_left(text, offset);
    let character = text[offset..].chars().next()?;
    let end = offset + character.len_utf8();
    Some(word_range_from_chars(
        offset,
        character,
        text[..offset].chars().rev(),
        text[end..].chars(),
    ))
}

pub(crate) fn line_range_at(text: &str, offset: usize) -> Range<usize> {
    let offset = clip_offset_left(text, offset);
    let start = text[..offset].rfind('\n').map_or(0, |newline| newline + 1);
    let end = text[offset..]
        .find('\n')
        .map_or(text.len(), |newline| offset + newline);
    start..end
}

fn clip_offset_left(text: &str, offset: usize) -> usize {
    let mut offset = offset.min(text.len());
    while !text.is_char_boundary(offset) {
        offset -= 1;
    }
    offset
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The word a double-click on the first `clicked` in `text` takes.
    fn word_at<'a>(text: &'a str, clicked: &str) -> &'a str {
        let offset = text.find(clicked).expect("the text holds what is clicked");
        &text[word_range_at(text, offset).expect("a range")]
    }

    #[test]
    fn test_character_kind() {
        for word in [
            'a', 'Z', '0', '_', 'é', 'ä', 'ö', 'ü', 'д', 'η', '엔', 'ש', 'ع', 'ह',
        ] {
            assert_eq!(CharacterKind::from(word), CharacterKind::Word, "{word}");
        }
        for other in [
            '.', ',', ';', '!', '?', '[', '{', '汉', 'か', 'カ', 'ー', 'ท', 'ក', 'မ',
        ] {
            assert_eq!(CharacterKind::from(other), CharacterKind::Other, "{other}");
        }
        for space in [' ', '\t', '\u{00A0}'] {
            assert_eq!(CharacterKind::from(space), CharacterKind::Whitespace);
        }
        for newline in ['\n', '\r'] {
            assert_eq!(CharacterKind::from(newline), CharacterKind::Newline);
        }
    }

    #[test]
    fn a_word_is_taken_whole_in_every_script_with_spaces() {
        assert_eq!(word_at("η εντροπία αυξάνει", "ροπία"), "εντροπία");
        assert_eq!(word_at("엔트로피 증가", "로피"), "엔트로피");
        assert_eq!(word_at("זה שלום עולם", "לום"), "שלום");
        assert_eq!(word_at("هذا علم جديد", "لم ج"), "علم");
        // The vowel signs and the sign that joins two letters are marks, not letters.
        assert_eq!(word_at("यह हिन्दी है", "न्दी"), "हिन्दी");
        // Hebrew points.
        assert_eq!(word_at("זה שָׁלוֹם", "לוֹ"), "שָׁלוֹם");
        assert_eq!(word_at("cafe\u{301}s open", "fe"), "cafe\u{301}s");
        assert_eq!(word_at("so Δx = 2", "Δ"), "Δx");
    }

    #[test]
    fn words_and_code_in_english_are_taken_as_before() {
        assert_eq!(word_at("call foo.bar()", "bar"), "bar");
        assert_eq!(word_at("call foo.bar()", "."), ".");
        assert_eq!(word_at("about 3.14 or", "14"), "14");
        assert_eq!(word_at("I don't", "don"), "don");
        assert_eq!(word_at("so 3×4 is", "×"), "3×4");
        assert_eq!(word_at("a  \t b", " \t"), "  \t ");
        assert_eq!(word_at("a\r\nb", "\r"), "\r");
        assert_eq!(word_at("a\r\nb", "\n"), "\n");
    }

    #[test]
    fn a_sign_of_several_characters_is_taken_whole_and_alone() {
        // Either half of a flag, and any person of a joined emoji.
        for clicked in ["🇫", "🇷"] {
            assert_eq!(word_at("in 🇫🇷🇩🇪 now", clicked), "🇫🇷");
        }
        for clicked in ["👩", "\u{200D}", "👧"] {
            assert_eq!(word_at("a👩\u{200D}👧b", clicked), "👩\u{200D}👧");
        }
        assert_eq!(word_at("❤\u{FE0F}love", "love"), "love");
        assert_eq!(word_at("ที่นี่", "\u{0E35}"), "ที่");
        assert_eq!(word_at("中文", "文"), "文");
    }
}
