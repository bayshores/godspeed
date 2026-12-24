// Modified for godspeed: this file is godspeed's own, where the parts of a right-to-left row stand (NOTICE-MODIFICATIONS.md).
//!
//! A flow lays out words, code and formulas as parts of their own, so the order
//! that the platform gives the letters of one part does not reach across them.

use super::MeasureItem;
use crate::text::right_to_left::starts_at_the_right;
use gpui::{Pixels, is_right_to_left};
use smallvec::{SmallVec, smallvec};
use std::ops::Range;
use unicode_bidi::{BidiInfo, Level};
use unicode_segmentation::UnicodeSegmentation as _;

/// Stands for an object or an image, which has no direction of its own.
const OBJECT: &str = "*";

/// Which way each character of a flow runs, in paragraphs that run from right
/// to left. Places are those of the flow.
pub(super) struct PartOrder {
    text: String,
    levels: Vec<Level>,
}

impl PartOrder {
    /// `None` for a flow without right-to-left text, whose parts stand in the
    /// order of the text.
    pub(super) fn new(items: &[MeasureItem]) -> Option<Self> {
        let texts = items.iter().map(|item| match item {
            MeasureItem::Text { text, .. } => text.as_ref(),
            MeasureItem::Object { .. } | MeasureItem::Image { .. } => OBJECT,
        });
        if !texts
            .clone()
            .any(|text| !text.is_ascii() && text.chars().any(is_right_to_left))
        {
            return None;
        }
        Some(Self::of(texts.collect()))
    }

    fn of(text: String) -> Self {
        let levels = BidiInfo::new(&text, Some(Level::rtl())).levels;
        Self { text, levels }
    }

    /// Whether the paragraph that holds the place `at` runs from right to left.
    pub(super) fn runs_right_to_left(&self, at: usize) -> bool {
        let start = self.text[..at].rfind('\n').map_or(0, |newline| newline + 1);
        starts_at_the_right(&self.text[start..])
    }

    /// Cuts `range` where the text changes direction, so that each piece runs
    /// one way. Signs and spaces between two left-to-right words are cut one by
    /// one, since a piece without a letter is always shaped from left to right.
    /// A sign made of several characters, such as an emoji with a skin tone,
    /// stays whole.
    pub(super) fn pieces(&self, range: Range<usize>) -> SmallVec<[Range<usize>; 1]> {
        let mut runs: SmallVec<[Range<usize>; 1]> = SmallVec::new();
        for (at, c) in self.text[range.clone()].char_indices() {
            let start = range.start + at;
            let end = start + c.len_utf8();
            match runs.last_mut() {
                Some(last) if self.levels[last.start] == self.levels[start] => last.end = end,
                _ => runs.push(start..end),
            }
        }
        runs.into_iter()
            .flat_map(|run| -> SmallVec<[Range<usize>; 1]> {
                let text = &self.text[run.clone()];
                if self.levels[run.start].is_ltr() || starts_at_the_right(text) {
                    return smallvec![run];
                }
                text.grapheme_indices(true)
                    .map(|(at, sign)| run.start + at..run.start + at + sign.len())
                    .collect()
            })
            .collect()
    }

    /// What to draw for the piece `text` at the place `at`: a bracket between two
    /// left-to-right words is shaped alone, where nothing tells the platform to
    /// turn it around.
    pub(super) fn drawn<'a>(&self, at: usize, text: &'a str) -> &'a str {
        if self.levels[at].is_ltr() {
            return text;
        }
        match text {
            "(" => ")",
            ")" => "(",
            "[" => "]",
            "]" => "[",
            "{" => "}",
            "}" => "{",
            "<" => ">",
            ">" => "<",
            "\u{2264}" => "\u{2265}",
            "\u{2265}" => "\u{2264}",
            "\u{00AB}" => "\u{00BB}",
            "\u{00BB}" => "\u{00AB}",
            "\u{2039}" => "\u{203A}",
            "\u{203A}" => "\u{2039}",
            _ => text,
        }
    }

    /// The left edge of each part of a row, for parts with their text and width
    /// in the order of the text.
    pub(super) fn left_edges(
        &self,
        parts: impl Iterator<Item = (Range<usize>, Pixels)>,
        row_width: Pixels,
    ) -> Vec<Pixels> {
        let (levels, widths): (Vec<Level>, Vec<Pixels>) = parts
            .map(|(text, width)| {
                let level = self.levels[text].iter().copied().max();
                (level.unwrap_or(Level::rtl()), width)
            })
            .unzip();
        // The spaces a row ends with are no part of its width. They hang off its
        // left edge, or after a left-to-right word take no room of their own.
        let overhang = widths.iter().copied().sum::<Pixels>() - row_width;
        let ends_to_the_left = levels.last().is_some_and(Level::is_rtl);
        let mut x = if ends_to_the_left {
            -overhang
        } else {
            Pixels::ZERO
        };
        let mut edges = vec![Pixels::ZERO; widths.len()];
        for ix in BidiInfo::reorder_visual(&levels) {
            edges[ix] = x;
            x += widths[ix];
            if ix + 1 == widths.len() && !ends_to_the_left {
                x -= overhang;
            }
        }
        edges
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::px;

    /// The parts of `row` in the order they stand, for characters 10 px wide.
    fn drawn(text: &str, parts: &[Range<usize>]) -> Vec<String> {
        let order = PartOrder::of(text.to_string());
        let width = |part: &Range<usize>| px(10.) * text[part.clone()].chars().count() as f32;
        let row_width = parts.iter().map(width).sum();
        let edges = order.left_edges(
            parts.iter().map(|part| (part.clone(), width(part))),
            row_width,
        );
        let mut drawn: Vec<_> = edges.into_iter().zip(parts).collect();
        drawn.sort_by(|(a, _), (b, _)| a.partial_cmp(b).unwrap());
        drawn
            .into_iter()
            .map(|(_, part)| text[part.clone()].to_string())
            .collect()
    }

    #[test]
    fn the_parts_of_a_right_to_left_row_run_to_the_left() {
        // Two Hebrew words around a code span.
        let text = "\u{05D0}\u{05D1} let \u{05D2}\u{05D3}";
        assert_eq!(
            drawn(text, &[0..5, 5..8, 8..13]),
            [" \u{05D2}\u{05D3}", "let", "\u{05D0}\u{05D1} "]
        );
    }

    #[test]
    fn left_to_right_parts_beside_each_other_keep_their_order() {
        // A formula between two code spans, after a Hebrew word.
        let text = "\u{05D0}\u{05D1} ab*cd";
        assert_eq!(
            drawn(text, &[0..5, 5..7, 7..8, 8..10]),
            ["ab", "*", "cd", "\u{05D0}\u{05D1} "]
        );
    }

    #[test]
    fn text_is_cut_where_it_changes_direction() {
        let text = "\u{05D0}\u{05D1} abc, 12 \u{05D2}";
        let order = PartOrder::of(text.to_string());
        let pieces: Vec<&str> = order
            .pieces(0..text.len())
            .into_iter()
            .map(|piece| &text[piece])
            .collect();
        assert_eq!(pieces, ["\u{05D0}\u{05D1} ", "abc, 12", " \u{05D2}"]);

        // The comma and the space between two code spans that hold no letter.
        let order = PartOrder::of("\u{05D0} *, *".to_string());
        assert_eq!(order.pieces(4..6).as_slice(), [4..5, 5..6]);
        // The Arabic comma is a sign too.
        let order = PartOrder::of("\u{05D0} *\u{060C} *".to_string());
        assert_eq!(order.pieces(4..7).as_slice(), [4..6, 6..7]);

        // An emoji of several characters is one sign: with a skin tone, with the mark that asks
        // for its picture, and one of three joined.
        for emoji in [
            "\u{1F44D}\u{1F3FD}",
            "\u{2764}\u{FE0F}",
            "\u{1F469}\u{200D}\u{1F52C}",
        ] {
            let text = format!("\u{05D0} *{emoji} *");
            let end = 4 + emoji.len();
            assert_eq!(
                PartOrder::of(text).pieces(4..end + 1).as_slice(),
                [4..end, end..end + 1]
            );
        }
    }

    #[test]
    fn a_bracket_beside_a_left_to_right_word_is_turned_around() {
        let text = "\u{05D0} (let), \u{05D0}";
        let order = PartOrder::of(text.to_string());
        assert_eq!(order.drawn(3, "("), ")");
        assert_eq!(order.drawn(7, ")"), "(");
        assert_eq!(order.drawn(8, ","), ",");
        assert_eq!(PartOrder::of("a (b)".to_string()).drawn(2, "("), "(");
    }

    #[test]
    fn the_spaces_a_right_to_left_row_ends_with_hang_off_its_left_edge() {
        let text = "\u{05D0}\u{05D1} ";
        let order = PartOrder::of(text.to_string());
        let edges = order.left_edges([(0..5, px(30.))].into_iter(), px(20.));
        assert_eq!(edges, [px(-10.)]);
        // After an English word they take no room of their own.
        let text = "\u{05D0} let us";
        let order = PartOrder::of(text.to_string());
        let parts = [(0..3, px(20.)), (3..7, px(40.))];
        assert_eq!(order.left_edges(parts.into_iter(), px(50.)), [px(30.), px(0.)]);
    }

    #[test]
    fn a_paragraph_runs_the_way_of_its_first_letter() {
        let text = "let \u{05D0}\n12 \u{05D0} let";
        let order = PartOrder::of(text.to_string());
        assert!(!order.runs_right_to_left(4));
        assert!(order.runs_right_to_left(text.len()));
    }

    #[test]
    fn a_flow_of_left_to_right_text_has_no_part_order() {
        let items = |text: &str| {
            [MeasureItem::Text {
                text: text.to_string().into(),
                links: Vec::new(),
                highlights: Vec::new(),
            }]
        };
        assert!(PartOrder::new(&items("na\u{00EF}ve \u{4E2D}\u{6587}")).is_none());
        assert!(PartOrder::new(&items("a \u{05D0} b")).is_some());
    }
}
