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
use gpui_kit::{AnyElement, App, Bounds, ElementId, Pixels, ScrollHandle, SharedString, Size, TestSupportExt as _, Window, div, px};

pub(crate) use self::panel::Panel;
use crate::derive::space_page::{Large, Layout, Rect, SpaceWords, drawn, stacked_at};
use crate::kit::glass::scaled_from_corner;
use crate::kit::reg_fills;
use crate::kit::writing_row::OnPress;
use crate::look::ActiveLook as _;
use crate::look::moves::Move;
use crate::motion::{self, Travel};
use crate::motion::words::{Layer, Mixed};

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
	pub(crate) on_add_deadline: OnPress,
	/// Whether every deadline shows, and what folds or unfolds them.
	pub(crate) all_deadlines: (bool, OnPress),
	/// Whether the teacher's note shows whole, and what folds or unfolds it.
	pub(crate) whole_note: (bool, OnPress),
}

/// A value of the page named `name` on its way to `target`: it glides on a resting page, and on a
/// tab switch it moves with the switch's words from the value each space's words had, so the room
/// and the panel's parts are one move.
pub(crate) fn with_the_words<T>(name: &str, target: f32, layers: &[Layer<T>], window: &mut Window, cx: &mut App) -> f32 {
	let mv = if layers.len() > 1 { Move::NONE } else { cx.look().moves.glide };
	let own = motion::to(format!("{PAGE}-{name}"), target, mv, Travel::Place, window, cx);
	let mixed = window.use_keyed_state(ElementId::Name(format!("{PAGE}:{name}-mixed").into()), cx, |_, _| Mixed::default());
	mixed.update(cx, |mixed, _| mixed.at(layers, own))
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
		.child(place(at.words.x - words::ROW_SIDE, at.words.y, at.words.w + words::ROW_SIDE).child(words).on_prepaint(keep(0)))
		.child(place(at.panel.x, at.panel.y, at.panel.w).child(panel).children(page.under_panel.map(|keys| div().pt(px(UNDER_PANEL)).child(keys))).on_prepaint(keep(1)))
		.test_support();
	let page_el = div()
		.id(reg_fills(&format!("scroll:{PAGE}"), "The space page fills the room beside any open file, its parts placed in it"))
		.size_full()
		.overflow_y_scroll()
		.track_scroll(page.scroll)
		.child(scaled_from_corner(parts, up))
		.child(div().h(page.foot))
		.test_support()
		.into_any_element();
	(page_el, SpaceParts { under_whole: drawn_parts(&under_whole, whole_up), title_obstacles: drawn_controls(&at, up, framed) })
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
