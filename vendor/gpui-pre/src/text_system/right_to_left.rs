// Modified for godspeed: this file is godspeed's own, the rows and the caret places of right-to-left text (NOTICE-MODIFICATIONS.md).
//!
//! The platform hands over a line's glyphs in the order they stand on the
//! screen. For right-to-left text that is not the order of the text, so where a
//! row breaks and where the caret stands cannot be read off the glyphs from left
//! to right. A line whose glyphs do follow the text never comes in here.

use super::line_layout::{LineLayout, ShapedGlyph, ShapedRun, WrapBoundary, WrappedLineLayout};
use crate::{FontId, GlyphId, Pixels, ShapedLine, point, px};
use smallvec::{SmallVec, smallvec};
use std::ops::Range;
use unicode_segmentation::UnicodeSegmentation as _;

/// Whether `c` is from a script written from right to left.
pub fn is_right_to_left(c: char) -> bool {
    matches!(
        c,
        '\u{0590}'..='\u{08FF}'
            | '\u{FB1D}'..='\u{FDFF}'
            | '\u{FE70}'..='\u{FEFF}'
            | '\u{10800}'..='\u{10FFF}'
            | '\u{1E800}'..='\u{1EFFF}'
    )
}

/// Whether the first letter of `text` is from a script written from right to
/// left, so that the platform lays the line out from its right end.
fn runs_to_the_left(text: &str) -> bool {
    text.chars()
        .find(|c| c.is_alphabetic())
        .is_some_and(is_right_to_left)
}

/// Glyphs next to each other that draw the same place of the text.
struct Cluster<'a> {
    glyphs: Vec<(FontId, &'a ShapedGlyph)>,
    index: usize,
    left: Pixels,
    right: Pixels,
}

impl LineLayout {
    /// Whether the glyphs stand on the screen in the order of the text.
    pub(super) fn glyphs_follow_text(&self) -> bool {
        self.runs
            .iter()
            .flat_map(|run| run.glyphs.iter().map(|glyph| glyph.index))
            .is_sorted()
    }

    /// Whether this line of `text` holds right-to-left text whose glyphs stand
    /// in another order than the text. Some left-to-right scripts swap single
    /// glyphs too, and those lines are none. A line that is one letter has no
    /// order to tell it by, so its letter does.
    pub(super) fn reads_right_to_left(&self, text: &str) -> bool {
        !text.is_ascii()
            && text.chars().any(is_right_to_left)
            && (!self.glyphs_follow_text() || self.draws_one_place() && runs_to_the_left(text))
    }

    /// Whether all glyphs draw the same place of the text.
    fn draws_one_place(&self) -> bool {
        let mut places = self
            .runs
            .iter()
            .flat_map(|run| run.glyphs.iter().map(|glyph| glyph.index));
        places
            .next()
            .is_some_and(|first| places.all(|place| place == first))
    }

    /// Core Text hangs the space that right-to-left text ends with off the left
    /// edge of the line, though it counts it in the width. This moves the glyphs
    /// so that they fill the line from its left edge, as all code here expects.
    pub(super) fn start_at_the_left_edge(&mut self) {
        let first = self.runs.iter().find_map(|run| run.glyphs.first());
        let Some(left) = first.map(|glyph| glyph.position.x) else {
            return;
        };
        if left >= px(0.) || self.glyphs_follow_text() {
            return;
        }
        for glyph in self.runs.iter_mut().flat_map(|run| &mut run.glyphs) {
            glyph.position.x -= left;
        }
    }

    /// The width of the text before `index` when the text is laid out alone,
    /// wherever its glyphs stand on the screen.
    pub fn advance_before(&self, index: usize) -> Pixels {
        if self.glyphs_follow_text() {
            return self.x_for_index(index);
        }
        self.clusters()
            .iter()
            .filter(|cluster| cluster.index < index)
            .map(|cluster| cluster.right - cluster.left)
            .sum()
    }

    /// The clusters from left to right. A vowel mark comes before its letter but
    /// stands over it, so the two are one cluster.
    fn clusters(&self) -> Vec<Cluster<'_>> {
        let mut clusters: Vec<Cluster> = Vec::new();
        for run in &self.runs {
            for glyph in &run.glyphs {
                let x = glyph.position.x;
                match clusters.last_mut() {
                    Some(last) if last.index == glyph.index || x < last.left => {
                        last.glyphs.push((run.font_id, glyph));
                        last.index = last.index.min(glyph.index);
                        last.left = last.left.min(x);
                    }
                    _ => clusters.push(Cluster {
                        glyphs: vec![(run.font_id, glyph)],
                        index: glyph.index,
                        left: x,
                        right: self.width,
                    }),
                }
            }
        }
        for ix in 1..clusters.len() {
            clusters[ix - 1].right = clusters[ix].left;
        }
        clusters
    }

    /// This line with one glyph for each cluster, in the order of the text, the
    /// way a left-to-right line comes from the platform. Only good for finding
    /// where the rows break.
    pub(super) fn in_text_order(&self) -> LineLayout {
        let mut clusters = self.clusters();
        clusters.sort_by_key(|cluster| cluster.index);
        let mut width = px(0.);
        let glyphs = clusters
            .iter()
            .map(|cluster| {
                let x = width;
                width += cluster.right - cluster.left;
                ShapedGlyph {
                    id: GlyphId(0),
                    position: point(x, px(0.)),
                    index: cluster.index,
                    is_emoji: false,
                }
            })
            .collect();
        LineLayout {
            font_size: self.font_size,
            width,
            ascent: self.ascent,
            descent: self.descent,
            runs: vec![ShapedRun {
                font_id: FontId(0),
                glyphs,
            }],
            len: self.len,
        }
    }

    /// This line with its glyphs put row by row, for rows that begin at
    /// `row_starts` in `text`: the rows follow the text, and the glyphs inside
    /// each stand as they did. The spaces a row ends with take no room, since
    /// in a right-to-left row they would push the words off its left edge.
    pub(super) fn split_into_rows(
        &self,
        text: &str,
        row_starts: &[usize],
    ) -> (LineLayout, SmallVec<[WrapBoundary; 1]>) {
        let clusters = self.clusters();
        let mut runs: Vec<ShapedRun> = Vec::new();
        let mut boundaries = SmallVec::new();
        let mut x = px(0.);
        for (row_ix, row) in row_ranges(row_starts, self.len).enumerate() {
            let words_end = if row_ix < row_starts.len() {
                row.start + text[row.clone()].trim_end_matches(' ').len()
            } else {
                row.end
            };
            for cluster in &clusters {
                if !row.contains(&cluster.index) {
                    continue;
                }
                for (font_id, glyph) in &cluster.glyphs {
                    if runs.last().is_none_or(|run| run.font_id != *font_id) {
                        runs.push(ShapedRun {
                            font_id: *font_id,
                            glyphs: Vec::new(),
                        });
                    }
                    let run_ix = runs.len() - 1;
                    let glyph_ix = runs[run_ix].glyphs.len();
                    if boundaries.len() < row_ix {
                        boundaries.push(WrapBoundary { run_ix, glyph_ix });
                    }
                    let mut glyph = (*glyph).clone();
                    glyph.position.x += x - cluster.left;
                    runs[run_ix].glyphs.push(glyph);
                }
                if cluster.index < words_end {
                    x += cluster.right - cluster.left;
                }
            }
        }
        let layout = LineLayout {
            font_size: self.font_size,
            width: x,
            ascent: self.ascent,
            descent: self.descent,
            runs,
            len: self.len,
        };
        (layout, boundaries)
    }
}

/// The text of each row, for rows that begin at 0 and at `row_starts`.
fn row_ranges(row_starts: &[usize], len: usize) -> impl Iterator<Item = Range<usize>> + '_ {
    std::iter::once(0)
        .chain(row_starts.iter().copied())
        .zip(row_starts.iter().copied().chain([len]))
        .map(|(start, end)| start..end)
}

/// A piece of a row that the caret can stand on either side of.
#[derive(Clone, Debug)]
struct CaretCluster {
    text: Range<usize>,
    left: Pixels,
    right: Pixels,
    right_to_left: bool,
}

impl CaretCluster {
    /// The place in the text at the left edge.
    fn left_index(&self) -> usize {
        if self.right_to_left {
            self.text.end
        } else {
            self.text.start
        }
    }

    /// The place in the text at the right edge.
    fn right_index(&self) -> usize {
        if self.right_to_left {
            self.text.start
        } else {
            self.text.end
        }
    }
}

/// One row of a right-to-left line: which text stands where on the screen,
/// measured from the row's left edge.
#[derive(Clone, Debug)]
pub(crate) struct CaretRow {
    pub(crate) text: Range<usize>,
    /// From left to right.
    clusters: Vec<CaretCluster>,
}

impl CaretRow {
    /// The rows of a line of `text` whose glyphs already stand row by row.
    pub(super) fn all(layout: &LineLayout, text: &str, row_starts: &[usize]) -> Vec<Self> {
        let clusters = layout.clusters();
        let line_runs_to_the_left = runs_to_the_left(text);
        row_ranges(row_starts, layout.len)
            .enumerate()
            .map(|(row_ix, row)| {
                let glyphs: Vec<&Cluster> = clusters
                    .iter()
                    .filter(|cluster| row.contains(&cluster.index))
                    .collect();
                let origin = match glyphs.first() {
                    Some(first) if row_ix > 0 => first.left,
                    _ => px(0.),
                };
                let mut in_text_order: Vec<usize> = (0..glyphs.len()).collect();
                in_text_order.sort_by_key(|ix| glyphs[*ix].index);
                let mut clusters: Vec<Option<CaretCluster>> = vec![None; glyphs.len()];
                for (order, ix) in in_text_order.iter().copied().enumerate() {
                    let before = order.checked_sub(1).map(|order| in_text_order[order]);
                    let after = in_text_order.get(order + 1).copied();
                    let start = glyphs[ix].index;
                    let end = after.map_or(row.end, |after| glyphs[after].index);
                    let first = text.get(start..).and_then(|text| text.chars().next());
                    let right_to_left = match first {
                        Some(c) if c.is_numeric() => false,
                        Some(c) if is_right_to_left(c) => true,
                        Some(c) if c.is_alphabetic() => false,
                        // A space or a sign goes the way of the text beside it,
                        // and a last one that stands apart the way of the line.
                        _ => {
                            before == Some(ix + 1)
                                || match after {
                                    Some(after) => after + 1 == ix,
                                    None => {
                                        line_runs_to_the_left && before.is_none_or(|b| b + 1 != ix)
                                    }
                                }
                        }
                    };
                    clusters[ix] = Some(CaretCluster {
                        text: start..end,
                        left: glyphs[ix].left - origin,
                        right: glyphs[ix].right - origin,
                        right_to_left,
                    });
                }
                Self {
                    text: row,
                    clusters: clusters.into_iter().flatten().collect(),
                }
            })
            .collect()
    }

    /// Where the caret stands at `index`: after the text before it, on the side
    /// that text runs to.
    pub(crate) fn caret_x(&self, index: usize) -> Pixels {
        let before = self
            .clusters
            .iter()
            .filter(|cluster| cluster.text.start < index)
            .max_by_key(|cluster| cluster.text.start);
        if let Some(cluster) = before {
            return if cluster.right_to_left {
                cluster.left
            } else {
                cluster.right
            };
        }
        match self
            .clusters
            .iter()
            .min_by_key(|cluster| cluster.text.start)
        {
            Some(cluster) if cluster.right_to_left => cluster.right,
            Some(cluster) => cluster.left,
            None => px(0.),
        }
    }

    /// The place in the text nearest to `x`.
    pub(crate) fn closest_index_for_x(&self, x: Pixels) -> usize {
        match self.cluster_at(x) {
            Some(cluster) if x - cluster.left <= cluster.right - x => cluster.left_index(),
            Some(cluster) => cluster.right_index(),
            None => self.text.end,
        }
    }

    /// The start of the text drawn at `x`, or the place at the row's nearer
    /// edge when nothing is drawn there.
    pub(crate) fn index_for_x(&self, x: Pixels) -> Result<usize, usize> {
        match self.cluster_at(x) {
            Some(cluster) if x < px(0.) => Err(cluster.left_index()),
            Some(cluster) if x >= cluster.right => Err(cluster.right_index()),
            Some(cluster) => Ok(cluster.text.start),
            None => Err(self.text.end),
        }
    }

    /// The cluster drawn at `x`, or the outermost one on that side.
    fn cluster_at(&self, x: Pixels) -> Option<&CaretCluster> {
        self.clusters
            .iter()
            .find(|cluster| x < cluster.right)
            .or(self.clusters.last())
    }

    /// The left and right edges of the pieces that draw `range`, from left to
    /// right. A range that draws nothing has one empty piece at its caret.
    fn boxes(&self, range: Range<usize>) -> SmallVec<[Range<Pixels>; 1]> {
        let mut boxes: SmallVec<[Range<Pixels>; 1]> = SmallVec::new();
        for cluster in &self.clusters {
            if cluster.text.end <= range.start || cluster.text.start >= range.end {
                continue;
            }
            match boxes.last_mut() {
                Some(last) if last.end == cluster.left => last.end = cluster.right,
                _ => boxes.push(cluster.left..cluster.right),
            }
        }
        if boxes.is_empty() {
            let x = self.caret_x(range.start);
            boxes.push(x..x);
        }
        boxes
    }
}

impl ShapedLine {
    /// The caret places, for a line of right-to-left text.
    fn caret_row(&self) -> Option<CaretRow> {
        self.layout
            .reads_right_to_left(&self.text)
            .then(|| CaretRow::all(&self.layout, &self.text, &[]))?
            .pop()
    }

    /// Where the caret stands at `index`. Unlike [`LineLayout::x_for_index`],
    /// this is right for right-to-left text too.
    pub fn caret_x_for_index(&self, index: usize) -> Pixels {
        match self.caret_row() {
            Some(row) => row.caret_x(index),
            None => self.x_for_index(index),
        }
    }

    /// The caret place nearest to `x`. Unlike
    /// [`LineLayout::closest_index_for_x`], this is right for right-to-left
    /// text too, and never between a letter and an accent with its own glyph.
    pub fn closest_caret_for_x(&self, x: Pixels) -> usize {
        if let Some(row) = self.caret_row() {
            return row.closest_index_for_x(x);
        }
        let index = self.closest_index_for_x(x);
        let sign = self
            .text
            .grapheme_indices(true)
            .map(|(start, sign)| start..start + sign.len())
            .find(|sign| sign.contains(&index));
        match sign {
            Some(sign) if self.x_for_index(sign.end) - x < x - self.x_for_index(sign.start) => {
                sign.end
            }
            Some(sign) => sign.start,
            None => index,
        }
    }

    /// The left and right edges of the pieces that draw `range`, from left to
    /// right: one, or several where the text changes direction.
    pub fn boxes_for_range(&self, range: Range<usize>) -> SmallVec<[Range<Pixels>; 1]> {
        match self.caret_row() {
            Some(row) => row.boxes(range),
            None => smallvec![self.x_for_index(range.start)..self.x_for_index(range.end)],
        }
    }
}

impl WrappedLineLayout {
    /// Whether this line holds right-to-left text whose glyphs stand in another
    /// order than the text.
    pub fn holds_right_to_left(&self) -> bool {
        !self.right_to_left_rows.is_empty()
    }

    /// Where in the text each row but the first begins.
    pub fn row_starts(&self) -> SmallVec<[usize; 1]> {
        if self.right_to_left_rows.is_empty() {
            self.wrap_boundaries
                .iter()
                .map(|boundary| self.runs()[boundary.run_ix].glyphs[boundary.glyph_ix].index)
                .collect()
        } else {
            self.right_to_left_rows
                .iter()
                .skip(1)
                .map(|row| row.text.start)
                .collect()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// "abg dhv" in Hebrew letters, one glyph of ten pixels for each.
    const HEBREW: (&str, &[usize]) = ("אבג דהו", &[11, 9, 7, 6, 4, 2, 0]);
    /// A Hebrew word inside an English line.
    const HEBREW_IN_ENGLISH: (&str, &[usize]) = ("a אבג b", &[0, 1, 6, 4, 2, 8, 9]);
    /// An English word inside a Hebrew line.
    const ENGLISH_IN_HEBREW: (&str, &[usize]) = ("אב cd הו", &[10, 8, 7, 5, 6, 4, 2, 0]);

    fn line((text, indices): (&str, &[usize])) -> ShapedLine {
        let places: Vec<(f32, usize)> = indices
            .iter()
            .enumerate()
            .map(|(position, index)| (position as f32 * 10., *index))
            .collect();
        line_at(text, indices.len() as f32 * 10., &places)
    }

    /// A line with a glyph at each place, for the text at each index.
    fn line_at(text: &str, width: f32, places: &[(f32, usize)]) -> ShapedLine {
        let mut line = ShapedLine {
            text: text.to_string().into(),
            ..Default::default()
        };
        *line = std::sync::Arc::new(layout_at(text, width, places));
        line
    }

    fn layout_at(text: &str, width: f32, places: &[(f32, usize)]) -> LineLayout {
        LineLayout {
            width: px(width),
            runs: vec![ShapedRun {
                font_id: FontId(0),
                glyphs: places
                    .iter()
                    .map(|(x, index)| ShapedGlyph {
                        id: GlyphId(0),
                        position: point(px(*x), px(0.)),
                        index: *index,
                        is_emoji: false,
                    })
                    .collect(),
            }],
            len: text.len(),
            ..Default::default()
        }
    }

    fn carets(line: &ShapedLine) -> Vec<(usize, f32)> {
        line.text
            .char_indices()
            .map(|(index, _)| index)
            .chain([line.text.len()])
            .map(|index| (index, f32::from(line.caret_x_for_index(index))))
            .collect()
    }

    fn boxes(line: &ShapedLine, range: Range<usize>) -> Vec<(f32, f32)> {
        line.boxes_for_range(range)
            .into_iter()
            .map(|piece| (f32::from(piece.start), f32::from(piece.end)))
            .collect()
    }

    #[test]
    fn the_caret_runs_from_the_right_edge_to_the_left() {
        assert_eq!(
            carets(&line(HEBREW)),
            [
                (0, 70.),
                (2, 60.),
                (4, 50.),
                (6, 40.),
                (7, 30.),
                (9, 20.),
                (11, 10.),
                (13, 0.),
            ]
        );
    }

    #[test]
    fn the_caret_stands_after_the_character_before_it_in_mixed_text() {
        assert_eq!(
            carets(&line(ENGLISH_IN_HEBREW)),
            [
                (0, 80.),
                (2, 70.),
                (4, 60.),
                (5, 50.),
                (6, 40.),
                (7, 50.),
                (8, 20.),
                (10, 10.),
                (12, 0.),
            ]
        );
        assert_eq!(
            carets(&line(HEBREW_IN_ENGLISH)),
            [
                (0, 0.),
                (1, 10.),
                (2, 20.),
                (4, 40.),
                (6, 30.),
                (8, 20.),
                (9, 60.),
                (10, 70.),
            ]
        );
    }

    #[test]
    fn a_click_picks_the_nearer_side_of_the_character_under_it() {
        let hebrew = line(HEBREW);
        for (x, index) in [
            (-5., 13),
            (1., 13),
            (9., 11),
            (32., 7),
            (38., 6),
            (69., 0),
            (90., 0),
        ] {
            assert_eq!(hebrew.closest_caret_for_x(px(x)), index, "at {x}");
        }
        // The two sides of the c of the English word.
        let mixed = line(ENGLISH_IN_HEBREW);
        assert_eq!(mixed.closest_caret_for_x(px(32.)), 5);
        assert_eq!(mixed.closest_caret_for_x(px(38.)), 6);
    }

    #[test]
    fn a_selected_range_is_drawn_where_its_characters_stand() {
        assert_eq!(boxes(&line(HEBREW), 0..6), [(40., 70.)]);
        assert_eq!(boxes(&line(HEBREW), 2..4), [(50., 60.)]);
        assert_eq!(boxes(&line(HEBREW), 4..4), [(50., 50.)]);
        // The b, the space, and the c, which stands apart from them.
        assert_eq!(
            boxes(&line(ENGLISH_IN_HEBREW), 2..6),
            [(30., 40.), (50., 70.)]
        );
    }

    #[test]
    fn a_line_whose_glyphs_follow_the_text_keeps_its_places() {
        let line = line(("abc", &[0, 1, 2]));
        assert!(line.caret_row().is_none());
        assert_eq!(carets(&line), [(0, 0.), (1, 10.), (2, 20.), (3, 30.)]);
        assert_eq!(boxes(&line, 1..3), [(10., 30.)]);
        assert_eq!(line.advance_before(2), px(20.));
    }

    #[test]
    fn a_click_on_the_last_letter_picks_its_nearer_side() {
        let abc = line(("abc", &[0, 1, 2]));
        for (x, index) in [(22., 2), (25., 2), (28., 3), (30., 3), (90., 3), (-5., 0)] {
            assert_eq!(abc.closest_index_for_x(px(x)), index, "at {x}");
            assert_eq!(abc.closest_caret_for_x(px(x)), index, "at {x}");
        }
        let one_letter = line(("é", &[0]));
        assert_eq!(one_letter.closest_index_for_x(px(2.)), 0);
        assert_eq!(one_letter.closest_index_for_x(px(8.)), 2);
        assert_eq!(line(("", &[])).closest_index_for_x(px(8.)), 0);
    }

    #[test]
    fn a_click_never_lands_between_a_letter_and_its_accent() {
        // The bar over the x has a glyph and a width of its own.
        let places = [(0., 0), (8., 1), (12., 2), (16., 4)];
        let clicks = [(7., 1), (9., 1), (11., 1), (13., 4), (15., 4)];
        let inside = line_at("ax\u{304}b", 24., &places);
        let last = line_at("ax\u{304}", 16., &places[..3]);
        for (x, index) in clicks {
            assert_eq!(inside.closest_caret_for_x(px(x)), index, "at {x}");
            assert_eq!(last.closest_caret_for_x(px(x)), index, "at {x}, at the end");
        }
        // The vowel sign stands before its letter, though it comes after it.
        let swapped = line(("कि", &[3, 0]));
        for (x, index) in [(2., 0), (9., 0), (12., 6), (18., 6)] {
            assert_eq!(swapped.closest_caret_for_x(px(x)), index, "at {x}");
        }
    }

    #[test]
    fn a_line_of_one_letter_ends_on_its_left() {
        assert_eq!(carets(&line(("א", &[0]))), [(0, 10.), (2, 0.)]);
        assert_eq!(carets(&line(("é", &[0]))), [(0, 0.), (2, 10.)]);
    }

    #[test]
    fn a_last_sign_goes_the_way_of_the_line() {
        // A full stop after an English word that ends a Hebrew sentence.
        let sentence = line(("אב cd.", &[7, 5, 6, 4, 2, 0]));
        assert_eq!(sentence.caret_x_for_index(8), px(0.));
        assert_eq!(sentence.closest_caret_for_x(px(-5.)), 8);
        // The end of a row whose English goes on in the next one.
        let text = "אב cd-ef";
        let layout = line((text, &[5, 6, 7, 8, 9, 4, 2, 0]));
        let (rows, _) = layout.split_into_rows(text, &[8]);
        let rows = CaretRow::all(&rows, text, &[8]);
        assert_eq!(rows[0].caret_x(8), px(30.));
    }

    #[test]
    fn a_vowel_mark_shares_the_place_of_its_letter() {
        // The mark of the first letter comes before it and stands over it.
        let line = line_at("שָא", 20., &[(0., 4), (13., 2), (10., 0)]);
        assert_eq!(boxes(&line, 0..4), [(10., 20.)]);
        assert_eq!(line.caret_x_for_index(4), px(10.));
        assert_eq!(line.advance_before(4), px(10.));
        assert_eq!(line.advance_before(6), px(20.));
    }

    #[test]
    fn a_space_that_hangs_off_the_left_edge_is_moved_into_the_line() {
        let mut hebrew = layout_at("אב ", 25., &[(-5., 4), (0., 2), (10., 0)]);
        hebrew.start_at_the_left_edge();
        let places: Vec<f32> = hebrew.runs[0]
            .glyphs
            .iter()
            .map(|glyph| f32::from(glyph.position.x))
            .collect();
        assert_eq!(places, [0., 5., 15.]);
        assert_eq!(hebrew.advance_before(4), px(20.));
    }

    #[test]
    fn swapped_glyphs_of_a_left_to_right_script_are_not_right_to_left() {
        assert!(line(("कि", &[3, 0])).caret_row().is_none());
    }

    #[test]
    fn the_width_before_a_place_counts_the_text_and_not_the_screen() {
        let hebrew = line(HEBREW);
        assert_eq!(hebrew.advance_before(0), px(0.));
        assert_eq!(hebrew.advance_before(6), px(30.));
        assert_eq!(hebrew.advance_before(13), px(70.));
    }
}
