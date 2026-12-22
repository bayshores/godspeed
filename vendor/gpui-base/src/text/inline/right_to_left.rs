// Modified for godspeed: this file is godspeed's own, which text a drag over right-to-left text selects (NOTICE-MODIFICATIONS.md).
//!
//! The width between two caret places tells nothing in right-to-left text, so a
//! drag is tested against the place where each glyph stands.

use super::{glyph_boxes, point_in_text_selection, range_boxes};
use gpui::{Bounds, Pixels, Point, TextAlign, TextLayout, WrappedLineLayout, point, size};
use std::{ops::Range, sync::Arc};
use unicode_bidi::{Direction, get_base_direction};

/// Whether the first letter of `text` is from a script written from right to
/// left, so that its rows are read from their right edge.
pub(crate) fn starts_at_the_right(text: &str) -> bool {
    get_base_direction(text) == Direction::Rtl
}

/// Whether a drag over `lines` must be tested glyph by glyph: they hold
/// right-to-left text, or their paragraph runs from right to left.
pub(crate) fn is_drawn_right_to_left(
    lines: &[Arc<WrappedLineLayout>],
    right_to_left: bool,
) -> bool {
    right_to_left || lines.iter().any(|line| line.holds_right_to_left())
}

/// The text that a drag between two points selects in `lines`, which start at
/// `origin`. Text that is a part of a row fills the height of `row`.
pub(crate) fn selected_range(
    lines: &[Arc<WrappedLineLayout>],
    origin: Point<Pixels>,
    line_height: Pixels,
    row: Option<Bounds<Pixels>>,
    right_to_left: bool,
    (start, end): (Point<Pixels>, Point<Pixels>),
) -> Option<Range<usize>> {
    glyph_boxes(lines, TextAlign::Left, Pixels::ZERO)
        .into_iter()
        .filter(|glyph| {
            let (top, height) = match row {
                Some(row) => (row.top(), row.size.height),
                None => (origin.y + line_height * glyph.row as f32, line_height),
            };
            let bounds = Bounds::new(
                point(origin.x + glyph.left, top),
                size(glyph.right - glyph.left, height),
            );
            span_in_selection(bounds, right_to_left, start, end)
        })
        .map(|glyph| glyph.text)
        .reduce(|all, text| all.start.min(text.start)..all.end.max(text.end))
}

/// Whether a drag between two points selects what fills `bounds`. In a
/// right-to-left paragraph the rows are read from their right edge, so there the
/// test is made on the mirrored picture.
pub(in crate::text) fn span_in_selection(
    bounds: Bounds<Pixels>,
    right_to_left: bool,
    start: Point<Pixels>,
    end: Point<Pixels>,
) -> bool {
    let mirrored = |at: Point<Pixels>| point(-at.x, at.y);
    let (left, start, end) = if right_to_left {
        (-bounds.right(), mirrored(start), mirrored(end))
    } else {
        (bounds.left(), start, end)
    };
    point_in_text_selection(
        point(left, bounds.top()),
        bounds.size.width,
        start,
        end,
        bounds.size.height,
    )
}

/// The rectangles behind the text of `range`, when `layout` holds right-to-left
/// text. Other text needs only its two ends.
pub(crate) fn range_quads(layout: &TextLayout, range: Range<usize>) -> Option<Vec<Bounds<Pixels>>> {
    let lines = layout.line_layouts();
    if !is_drawn_right_to_left(&lines, false) {
        return None;
    }
    let origin = layout.bounds().origin;
    let line_height = layout.line_height();
    let quads = range_boxes(&glyph_boxes(&lines, TextAlign::Left, Pixels::ZERO), range)
        .into_iter()
        .map(|(row, left, right)| {
            Bounds::new(
                origin + point(left, line_height * row as f32),
                size(right - left, line_height),
            )
        })
        .collect();
    Some(quads)
}

#[cfg(test)]
mod tests {
    use super::super::{
        Inline, PaintedSelectionLayout, project_selection,
        test_draw::in_prepaint,
        test_fonts::{BODY, WideMonoTextSystem},
        text_runs,
    };
    use super::*;
    use gpui::{
        App, AvailableSpace, IntoElement as _, SharedString, StyledText, TestApp, TextStyle,
        Window, px,
    };

    /// Three Hebrew words. At 68 px the first two stand on the first row.
    const HEBREW: &str = "אבג דהו זחט";
    const ORIGIN: Point<Pixels> = Point {
        x: px(7.),
        y: px(11.),
    };

    /// Lays `text` out in characters 8 px wide, with rows of `width`.
    fn layout(text: &str, width: f32, window: &mut Window, cx: &mut App) -> TextLayout {
        let style = TextStyle {
            font_family: BODY.into(),
            ..Default::default()
        };
        let styled = StyledText::new(SharedString::from(text.to_string())).with_runs(text_runs(
            text.len(),
            &style,
            &[],
        ));
        let layout = styled.layout().clone();
        let mut element = styled.into_any_element();
        element.layout_as_root(
            size(
                AvailableSpace::Definite(px(width)),
                AvailableSpace::MinContent,
            ),
            window,
            cx,
        );
        element.prepaint_at(ORIGIN, window, cx);
        layout
    }

    /// The text a drag selects, between two places given by their distance
    /// from the left edge and their row.
    fn dragged<'a>(
        text: &'a str,
        layout: &TextLayout,
        right_to_left: bool,
        from: (f32, usize),
        to: (f32, usize),
    ) -> &'a str {
        let place = |(x, row): (f32, usize)| {
            ORIGIN + point(px(x), layout.line_height() * (row as f32 + 0.5))
        };
        let (from, to) = (place(from), place(to));
        let painted = PaintedSelectionLayout::new(layout);
        let shown = project_selection(text, layout, None, right_to_left, from, to).unwrap();
        let copied = project_selection(text, &painted, None, right_to_left, from, to).unwrap();
        assert_eq!((shown.start, shown.end), (copied.start, copied.end));
        &text[shown.start..shown.end]
    }

    #[test]
    fn a_drag_over_a_right_to_left_paragraph_reads_from_its_right_edge() {
        let mut app = TestApp::with_text_system(Arc::new(WideMonoTextSystem));
        in_prepaint(&mut app, |window, cx| {
            let layout = layout(HEBREW, 68., window, cx);
            for (from, to, selected) in [
                // The first word, the whole row, and from the second word on.
                ((70., 0), (34., 0), "אבג"),
                ((70., 0), (-4., 0), "אבג דהו "),
                ((26., 0), (10., 1), "דהו זח"),
            ] {
                assert_eq!(dragged(HEBREW, &layout, true, from, to), selected);
                assert_eq!(dragged(HEBREW, &layout, true, to, from), selected);
            }
        });
    }

    #[test]
    fn a_right_to_left_word_in_an_english_sentence_is_selected_where_it_stands() {
        let mut app = TestApp::with_text_system(Arc::new(WideMonoTextSystem));
        in_prepaint(&mut app, |window, cx| {
            let text = "a אבג b";
            let layout = layout(text, 1000., window, cx);
            assert_eq!(dragged(text, &layout, false, (16., 0), (40., 0)), "אבג");
            assert_eq!(dragged(text, &layout, false, (0., 0), (14., 0)), "a ");
        });
    }

    #[test]
    fn the_rectangles_of_right_to_left_text_stand_behind_it() {
        let mut app = TestApp::with_text_system(Arc::new(WideMonoTextSystem));
        in_prepaint(&mut app, |window, cx| {
            let hebrew = layout(HEBREW, 68., window, cx);
            let height = hebrew.line_height();
            // The second word, and the first letter of the third.
            assert_eq!(
                range_quads(&hebrew, 7..16),
                Some(vec![
                    Bounds::new(ORIGIN, size(px(24.), height)),
                    Bounds::new(ORIGIN + point(px(16.), height), size(px(8.), height)),
                ])
            );
            assert_eq!(range_quads(&layout("abc", 68., window, cx), 0..2), None);

            // Every row takes the pointer over its whole width, and a row above
            // another a half line more.
            let rows: Vec<Pixels> = Inline::text_line_bounds(
                &PaintedSelectionLayout::new(&hebrew),
                height,
                Bounds::new(ORIGIN, size(px(1000.), px(1000.))),
            )
            .into_iter()
            .map(|row| row.size.width.round())
            .collect();
            assert_eq!(rows, [(px(56.) + height / 2.).round(), px(24.)]);
        });
    }
}
