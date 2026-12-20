//! A space's page: its large words at the left and one glass panel at the right, or both in one
//! column under 1200 wide. A change of layout travels on the Zen spring; a very wide window draws
//! the page one size up. Where the parts sit comes from `derive::space_page`; the words and the
//! panel are drawn by `words` and `panel`.

mod panel;
mod words;

use std::cell::Cell;
use std::rc::Rc;

use gpui_kit::base::ElementExt as _;
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Bounds, Pixels, ScrollHandle, SharedString, Size, TestSupportExt as _, Window, div, px};

pub(crate) use self::panel::Panel;
use crate::derive::space_page::{Large, Layout, Rect, SpaceWords, drawn, stacked_at};
use crate::kit::changing::with_the_words;
use crate::kit::glass::scaled_from_corner;
use crate::kit::reg_fills;
use crate::kit::writing_row::OnPress;
use crate::look::ActiveLook as _;
use crate::motion::words::Layer;

pub(crate) const PAGE: &str = "progress";
/// The mark of a page hidden whole under the open file.
pub(crate) const HIDDEN_UNDER_FILE: &str = "hidden-under-file";
/// A chevron at the end of a tile or a row.
const CHEVRON: f32 = 16.;
/// From the panel to the keys under it.
const UNDER_PANEL: f32 = 12.;

/// What pressing a deadline does, given its id.
pub(crate) type OnDeadline = Rc<dyn Fn(SharedString, &mut Window, &mut App)>;

/// The two parts' heights as last laid out, at one size: the words', the panel's without its parts
/// that come and go with a switch (which the panel gives each frame), how much of the words' is
/// the teacher's note unfolded below its line, and the words' height they glide to.
pub(crate) type Measured = Rc<Cell<(f32, f32, f32, f32)>>;

pub(crate) struct SpacePage<'a> {
	/// The room under the top bar and above the lasting corner card, which the page lays out in.
	pub(crate) room: Size<Pixels>,
	/// How far right of the page's left edge `room` stands: as wide as the page, or while a switch
	/// carries the layout across, the width it lays out at (`SpaceMotion::laid_width`), against the
	/// page's right edge.
	pub(crate) shift: f32,
	/// While a switch carries the layout across, the height of the words standing in one column
	/// (`SpaceMotion::column_words_to`); otherwise the words' height moves with a switch's words.
	pub(crate) column_words_to: Option<f32>,
	/// The room the corner card stands in under `room`. The page's scroll runs on through it to the
	/// window's foot, so the card floats over the page and its last part scrolls out from under it.
	pub(crate) foot: Pixels,
	/// The room the whole corner card would take under the page, to tell where the parts would lie then.
	pub(crate) whole: Pixels,
	/// The page's width at rest (after any file pane opens or closes), so the corner card's form does
	/// not bounce while the page travels between layouts.
	pub(crate) rest_width: Pixels,
	/// The words now, with the words they replace while a tab switch slides them.
	pub(crate) words: Vec<Layer<Rc<SpaceWords>>>,
	/// From side by side (0) to one column (1).
	pub(crate) stacked: f32,
	pub(crate) measured: &'a Measured,
	pub(crate) scroll: &'a ScrollHandle,
	pub(crate) keys: WordKeys,
	pub(crate) panel: Panel,
	/// Keys under the panel, which the page centers with it.
	pub(crate) under_panel: Option<AnyElement>,
}

/// What the keys among the large words do.
pub(crate) struct WordKeys {
	pub(crate) on_deadline: OnDeadline,
	/// Whether every deadline shows, and what folds or unfolds them.
	pub(crate) all_deadlines: (bool, OnPress),
	/// Whether the teacher's note shows whole, and what folds or unfolds it.
	pub(crate) whole_note: (bool, OnPress),
}

/// Where a space page's words and panel lie for corner-card placement: `under_whole` gives their
/// bounds at rest with the whole corner card under the page (to choose whole vs title form), and
/// `title_obstacles` gives the actual drawn words and panel active-controls bounds for the current
/// resting-title layout (to yield the collapsed title row sideways).
pub(crate) struct SpaceParts {
	pub(crate) under_whole: [Rect; 2],
	pub(crate) title_obstacles: [Rect; 2],
}

/// The page, and where its words and panel lie for corner-card placement.
pub(crate) fn space_page(page: SpacePage<'_>, window: &mut Window, cx: &mut App) -> (AnyElement, SpaceParts) {
	let (w, page_h) = (f32::from(page.room.width), f32::from(page.room.height));
	let (words_h, panel_rest, hang, words_to) = page.measured.get();
	// The height the words come to, which centers one column, moves with a switch's words as the
	// panel's room does, and glides on a resting page. A switch carrying the layout across holds the
	// column's height still, as the layout itself carries the parts between their places.
	let words_to = page.column_words_to.unwrap_or_else(|| with_the_words(PAGE, "words-to", words_to, &page.words, window, cx));
	let framed = page.panel.framed;
	let (panel, moving) = panel::panel(page.panel, page.words.clone(), window, cx);
	let heights = (words_h, panel_rest + moving, hang, words_to);
	let grow = cx.look().tokens.text_grow();
	let (at, up) = drawn(w, page_h, heights, page.stacked, grow);
	let rest_w = f32::from(page.rest_width);
	let empty = page.words.last().is_some_and(|layer| layer.words.large == Large::Empty);
	let (under_whole, whole_up) = drawn(rest_w, page_h + f32::from(page.foot - page.whole), heights, stacked_at(rest_w, empty, grow), grow);

	// The note's row measures how far it hangs below its line this frame, before the words do.
	let (hanging, heading) = (Rc::new(Cell::new(0.)), Rc::new(Cell::new(0.)));
	let words = words::words(page.words, at.words.w, page.keys, (&hanging, &heading), window, cx);
	let measured = page.measured.clone();
	let keep = move |which: usize| {
		let (measured, hanging, heading) = (measured.clone(), hanging.clone(), heading.clone());
		move |bounds: Bounds<Pixels>, window: &mut Window, _: &mut App| {
			let (mut words_h, mut panel_rest, mut hang, mut words_to) = measured.get();
			if which == 0 {
				(words_h, hang, words_to) = (f32::from(bounds.size.height), hanging.get(), heading.get());
			} else {
				panel_rest = f32::from(bounds.size.height) - moving;
			}
			if measured.replace((words_h, panel_rest, hang, words_to)) != (words_h, panel_rest, hang, words_to) {
				crate::motion::redraw_next_frame(window);
			}
		}
	};
	let place = |x: f32, y: f32, w: f32| div().absolute().left(px(x)).top(px(y)).w(px(w));
	let parts = div()
		.id(reg_fills(&format!("{PAGE}:parts"), "The large words and the panel are placed in it at their layout's spots"))
		.relative()
		.w(px(w / up))
		.h(px(at.height))
		.child(place(at.words.x - words::ROW_SIDE, at.words.y, at.words.w + words::ROW_SIDE).block_mouse_except_scroll().child(words).on_prepaint(keep(0)))
		.child(place(at.panel.x, at.panel.y, at.panel.w).block_mouse_except_scroll().child(panel).children(page.under_panel.map(|keys| div().pt(px(UNDER_PANEL)).child(keys))).on_prepaint(keep(1)))
		.test_support();
	let page_el = div()
		.id(reg_fills(&format!("scroll:{PAGE}"), "The space page fills the room beside any open file, its parts placed in it"))
		.size_full()
		.overflow_y_scroll()
		.track_scroll(page.scroll)
		.child(div().id(reg_fills(&format!("{PAGE}:laid"), "As wide as the page lays out, its parts drawn larger in it")).relative().left(px(page.shift)).w(px(w)).child(scaled_from_corner(parts, up)).test_support())
		.child(div().h(page.foot))
		.test_support()
		.into_any_element();
	let title_obstacles = drawn_controls(&at, up, framed).map(|part| Rect { x: part.x + page.shift, ..part });
	(page_el, SpaceParts { under_whole: drawn_parts(&under_whole, whole_up), title_obstacles })
}

/// The words' and the panel's boxes as drawn `up` times larger: the words reach out by their rows' side.
fn drawn_parts(at: &Layout, up: f32) -> [Rect; 2] {
	let words = Rect { x: at.words.x - words::ROW_SIDE, w: at.words.w + words::ROW_SIDE, ..at.words };
	[words.scaled(up), at.panel.scaled(up)]
}

/// The actual drawn words box and panel active-controls box as drawn `up` times larger: words keep
/// their full right edge, while the panel insets by its outer frame padding plus the composer's
/// 16 pt horizontal padding so the collapsed title row yields to real controls.
fn drawn_controls(at: &Layout, up: f32, framed: f32) -> [Rect; 2] {
	let words = Rect { x: at.words.x - words::ROW_SIDE, w: at.words.w + words::ROW_SIDE, ..at.words };
	let panel_inset = framed * panel::PAD + 16.;
	let panel = Rect { w: (at.panel.w - panel_inset).max(0.), ..at.panel };
	[words.scaled(up), panel.scaled(up)]
}
