// Modified for godspeed: the caret, clicks and the selection in right-to-left text (NOTICE-MODIFICATIONS.md).
//! A visual row whose offsets remain in source UTF-8 bytes.
use gpui::{App, Pixels, Point, ShapedLine, SharedString, TextAlign, Window, point, px};
// Modified for godspeed.
use smallvec::{SmallVec, smallvec};
use std::ops::Range;

pub(crate) struct InlineFragment {
    pub(crate) range: Range<usize>,
    pub(crate) x: Pixels,
    pub(crate) width: Pixels,
    pub(crate) text: Option<ShapedLine>,
}

pub(crate) struct InputLine {
    pub(crate) len: usize,
    pub(crate) width: Pixels,
    pub(crate) text: SharedString,
    content: Content,
}
// A shaped row is boxed: `ShapedLine` keeps its decoration runs inline, kilobytes
// per row, and a long wrapped line lays out tens of thousands of unshaped rows
// that would otherwise each be that large. Only shaped rows near the viewport
// pay the allocation.
enum Content {
    Text(Box<ShapedLine>),
    Inline(Vec<InlineFragment>),
}
impl From<ShapedLine> for InputLine {
    fn from(line: ShapedLine) -> Self {
        Self {
            len: line.len,
            width: line.width,
            text: line.text.clone(),
            content: Content::Text(Box::new(line)),
        }
    }
}
impl InputLine {
    pub(crate) fn inline(text: SharedString, fragments: Vec<InlineFragment>) -> Self {
        let width = fragments.last().map_or(px(0.), |f| f.x + f.width);
        Self {
            len: text.len(),
            text,
            width,
            content: Content::Inline(fragments),
        }
    }
    /// A row away from the viewport, keeping its length without being shaped.
    ///
    /// It has no glyphs and no width: it is never painted where it can be seen, and only its
    /// length is needed to place the rows after it.
    pub(crate) fn unshaped(len: usize) -> Self {
        Self {
            len,
            width: px(0.),
            text: SharedString::default(),
            content: Content::Inline(Vec::new()),
        }
    }
    pub(crate) fn x_for_index(&self, ix: usize) -> Pixels {
        self.place(ix, |line, ix| line.x_for_index(ix))
    }
    /// Modified for godspeed: where the caret stands at `ix`, in right-to-left text too.
    pub(crate) fn caret_x_for_index(&self, ix: usize) -> Pixels {
        self.place(ix, |line, ix| line.caret_x_for_index(ix))
    }
    /// Modified for godspeed: the left and right edges of the pieces that draw `range`, from left
    /// to right. There is always one at least, and several where the text changes direction.
    pub(crate) fn boxes_for_range(&self, range: Range<usize>) -> SmallVec<[Range<Pixels>; 1]> {
        match &self.content {
            Content::Text(line) => line.boxes_for_range(range),
            Content::Inline(_) => {
                smallvec![self.x_for_index(range.start)..self.x_for_index(range.end)]
            }
        }
    }
    /// Modified for godspeed: the pieces of `range`, with a cell `newline_width` wide for the
    /// newline after the row. It stands past the row's end: on the left in right-to-left text.
    pub(crate) fn boxes_with_newline(
        &self,
        range: Range<usize>,
        newline_width: Pixels,
    ) -> SmallVec<[Range<Pixels>; 1]> {
        let mut boxes = self.boxes_for_range(range);
        boxes.retain(|piece| piece.start < piece.end);
        if unicode_bidi::get_base_direction(self.text.as_ref()) == unicode_bidi::Direction::Rtl {
            match boxes.first_mut() {
                Some(first) if first.start <= px(0.) => first.start = -newline_width,
                _ => boxes.insert(0, -newline_width..px(0.)),
            }
        } else {
            let end = self.width + newline_width;
            match boxes.last_mut() {
                Some(last) if last.end >= self.width => last.end = end,
                _ => boxes.push(self.width..end),
            }
        }
        boxes
    }
    /// Modified for godspeed: the place of `ix`, which `in_line` finds inside a shaped line.
    fn place(&self, ix: usize, in_line: impl Fn(&ShapedLine, usize) -> Pixels) -> Pixels {
        match &self.content {
            Content::Text(line) => in_line(line, ix),
            Content::Inline(fragments) => {
                for f in fragments {
                    if ix < f.range.end {
                        return f.x
                            + f.text.as_ref().map_or(
                                if ix <= f.range.start { px(0.) } else { f.width },
                                |line| in_line(line, ix.saturating_sub(f.range.start)),
                            );
                    }
                }
                self.width
            }
        }
    }
    pub(crate) fn closest_index_for_x(&self, x: Pixels) -> usize {
        match &self.content {
            // Modified for godspeed.
            Content::Text(line) => line.closest_caret_for_x(x),
            Content::Inline(fragments) => {
                for f in fragments {
                    if x <= f.x + f.width {
                        return f.text.as_ref().map_or(
                            if x - f.x < f.width / 2. {
                                f.range.start
                            } else {
                                f.range.end
                            },
                            |line| f.range.start + line.closest_caret_for_x(x - f.x),
                        );
                    }
                }
                self.len
            }
        }
    }
    pub(crate) fn index_for_x(&self, x: Pixels) -> Option<usize> {
        match &self.content {
            // Modified for godspeed: no letter stands left of a row. Right-to-left text ends there.
            Content::Text(line) => line.index_for_x(x).filter(|_| x >= px(0.)),
            Content::Inline(_) => {
                (x >= px(0.) && x <= self.width).then(|| self.closest_index_for_x(x))
            }
        }
    }
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn paint(
        &self,
        pos: Point<Pixels>,
        height: Pixels,
        align: TextAlign,
        width: Option<Pixels>,
        window: &mut Window,
        cx: &mut App,
    ) {
        self.paint_pass(pos, height, align, width, false, window, cx);
    }
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn paint_background(
        &self,
        pos: Point<Pixels>,
        height: Pixels,
        align: TextAlign,
        width: Option<Pixels>,
        window: &mut Window,
        cx: &mut App,
    ) {
        self.paint_pass(pos, height, align, width, true, window, cx);
    }
    #[allow(clippy::too_many_arguments)]
    fn paint_pass(
        &self,
        pos: Point<Pixels>,
        height: Pixels,
        align: TextAlign,
        width: Option<Pixels>,
        background: bool,
        window: &mut Window,
        cx: &mut App,
    ) {
        let paint = |line: &ShapedLine, pos, align, width, window: &mut Window, cx: &mut App| {
            if background {
                let _ = line.paint_background(pos, height, align, width, window, cx);
            } else {
                let _ = line.paint(pos, height, align, width, window, cx);
            }
        };
        match &self.content {
            Content::Text(line) => paint(line, pos, align, width, window, cx),
            Content::Inline(fragments) => {
                let remaining = (width.unwrap_or(self.width) - self.width).max(px(0.));
                let offset = match align {
                    TextAlign::Right => remaining,
                    TextAlign::Center => remaining / 2.,
                    _ => px(0.),
                };
                for f in fragments {
                    if let Some(line) = &f.text {
                        paint(
                            line,
                            pos + point(offset + f.x, px(0.)),
                            TextAlign::Left,
                            None,
                            window,
                            cx,
                        );
                    }
                }
            }
        }
    }
}
