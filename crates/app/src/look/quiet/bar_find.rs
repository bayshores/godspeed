//! A page's Find in the top bar. Closed it is one word tile; open it takes the place of the page's
//! other words: the field, then the count and the tiles to the place before and after where the
//! page has them, then Close. It comes and goes as one piece: one room opens from the key
//! (`top_bar/page_words.rs`), the field's part and its keys' part of it in step, and the field and
//! its keys fade in together once the room is nearly open; closing, they fade out together where
//! they stand, more quickly, as the room shuts, before it reaches the keys. The page does the
//! finding.

use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::h_flex;
use gpui_kit::component::input::InputState;
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, ElementId, Entity, MouseButton, TestSupportExt as _, Window, div, px};

use super::top_bar::{BarWord, between_looks};
use crate::kit::words::{Role, Words, bar_width_of};
use crate::kit::{bar_tile, clipping, ctl, field, glass, pixel};
use crate::look::ActiveLook as _;
use crate::look::moves::{Curve, Move};
use crate::motion::{self, Travel};

pub(super) type OnBar = Rc<dyn Fn(&mut Window, &mut App)>;
type OnStep = Rc<dyn Fn(bool, &mut Window, &mut App)>;

/// Where the matches are and how to walk them: the line ("2 of 5", "No match") and a step forward
/// (`true`) or back.
#[derive(Clone)]
pub(super) struct Found {
	pub(super) said: Option<String>,
	pub(super) step: OnStep,
}

pub(super) struct BarFind {
	/// Its name, as the key's tip and the field's hint ("Find a file").
	pub(super) label: &'static str,
	/// The field while Find is open.
	pub(super) field: Option<Entity<InputState>>,
	pub(super) found: Option<Found>,
	pub(super) on_open: OnBar,
	pub(super) on_close: OnBar,
	/// How far the field's room has traveled from the compact look's to the wide look's.
	pub(super) wide: f32,
}

/// Measured rest widths of Find's parts so the growing well and its tail controls size cleanly
/// inside the animated width on every frame.
#[derive(Clone, Copy)]
struct FindSizes {
	closed_w: f32,
	field_w: f32,
	said_w: f32,
	square: f32,
	tail_w: f32,
}

impl FindSizes {
	/// The count's room beside the field, with its gap.
	fn said_slot(self) -> f32 {
		if self.said_w > 0. { self.said_w + bar_tile::GAP } else { 0. }
	}
}

/// How far open the room must be before the field and its keys show: then the keys' room is
/// whole but for a few points, so no key shows cut as they fade in.
const OPEN_ENOUGH: f32 = 0.92;

/// The field and its keys fading out: even, so no frame at 120 a second changes them by more than
/// a tenth, and over before the shutting room reaches the keys.
const LEAVE: Move = Move::ms(90, Curve::Linear);

/// Find's room on its way between the key and the open field: its width last drawn, and whether it
/// was shutting then.
#[derive(Clone, Copy, Default)]
struct Way {
	width: f32,
	closing: bool,
}

/// Find as one of the page's words, at its width at rest: the word, or the field with what is
/// beside it.
pub(super) fn bar_find(find: BarFind, window: &Window, cx: &App) -> BarWord {
	let closed_w = bar_tile::words_width("Find", window, cx);
	let field_w = field_width(find.wide);
	let square = f32::from(cx.look().tokens.size.bar_tile_h());
	let said_w = find
		.found
		.as_ref()
		.and_then(|found| found.said.as_deref())
		.map_or(0., |said| SAID_LEAST.max(2. * SAID_PAD + f32::from(bar_width_of(said, Role::Count, false, window, cx))));
	let steps_w = if find.found.is_some() { 2. * (square + bar_tile::GAP) } else { 0. };
	let mut sizes = FindSizes { closed_w, field_w, said_w, square, tail_w: 0. };
	sizes.tail_w = bar_tile::GAP + sizes.said_slot() + steps_w + square;
	let open = find.field.is_some();
	let width = if open { field_w + sizes.tail_w } else { closed_w };
	BarWord::growing("head:find", width, open, move |shown_w, window, cx| find_tile(&find, sizes, shown_w, window, cx))
}

/// The field's width, `wide` of the way from the compact look's to the wide look's.
fn field_width(wide: f32) -> f32 {
	between_looks(150., 220., wide)
}

/// The least width of the count beside the field, and its room each side.
const SAID_LEAST: f32 = 64.;
const SAID_PAD: f32 = 12.;

/// How much of the count, ending `from_right` points from the right edge, is revealed inside
/// `tail_room` as its room opens beside an open field: invisible until most of it has cleared the
/// edge, and 1 once whole.
fn reveal_opacity(tail_room: f32, from_right: f32, item_w: f32) -> f32 {
	let uncovered = tail_room - from_right;
	((uncovered - item_w * 0.72) / (item_w * 0.28).max(1.)).clamp(0., 1.)
}

/// The rounded Find well, sized to `well_w` with all four corners intact, cross-fading the key's
/// `"Find"` (`find_op`) with the field, and the input at `tone`, the field's and its keys' one fade.
fn find_well(field: &Entity<InputState>, well_w: f32, (find_op, tone): (f32, f32), cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let bar = tokens.bar;
	let input_op = tone;
	let field_h = (tokens.bar_type.ui.line + px(6.)).max(px(30.));
	let input = field::bar_input(field, Role::Ui, bar.ink, field_h, px(3.), cx);
	let input_box = div().flex_1().min_w_0().overflow_hidden().opacity(input_op).child(input);
	let fading_label = (find_op > 0.01).then(|| {
		div().absolute().inset_0().px(px(bar_tile::PAD_X)).flex().items_center().opacity(find_op).child(Words::new("Find", Role::Ui, bar.ink).fixed())
	});
	let tile_bg = (find_op > 0.01).then(|| div().absolute().inset_0().opacity(find_op).child(glass::backdrop(tokens.glass.tile)));
	let well_bg = div().absolute().inset_0().opacity(1. - find_op).child(pixel::notched_backdrop(bar.ink.opacity(0.1), None));
	div()
		.id(ctl("head", "find-field"))
		.relative()
		.flex_none()
		.w(px(well_w))
		.h(tokens.size.bar_tile_h())
		.px(px(12.))
		.flex()
		.items_center()
		.occlude()
		.on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
		.child(well_bg)
		.children(tile_bg)
		.child(input_box)
		.children(fading_label)
		.test_support()
		.into_any_element()
}

fn find_tile(find: &BarFind, sizes: FindSizes, shown_w: Option<f32>, window: &mut Window, cx: &mut App) -> AnyElement {
	let Some(field) = &find.field else {
		let open = find.on_open.clone();
		return bar_tile::words("head", "find", "Find", cx).tip(find.label).on_click(move |_, window, cx| open(window, cx)).into_any_element();
	};
	let total_w = sizes.field_w + sizes.tail_w;
	let growing = shown_w.filter(|&w| w < total_w - 0.5);
	let (share, closing) = room_share(sizes, growing, window, cx);
	let well_w = match growing {
		None => sizes.field_w,
		// Shutting, the keys keep their place while they fade, and the room is taken from the field
		// down to the key's width before it reaches them.
		Some(w) if closing => (w - sizes.tail_w).max(sizes.closed_w.min(w)),
		Some(_) => sizes.closed_w + share * (sizes.field_w - sizes.closed_w),
	};
	let tail_room = growing.map_or(sizes.tail_w, |w| (w - well_w).max(0.));
	let whole = growing.is_none() || (!closing && share >= OPEN_ENOUGH);
	let tone = motion::to("head:find-tone", if whole { 1_f32 } else { 0. }, if whole { cx.look().moves.key } else { LEAVE }, Travel::Tone, window, cx).clamp(0., 1.);
	// The key's word shows again only as the room is all but shut, the same way back.
	let find_op = growing.map_or(0., |_| (1. - share * (sizes.field_w - sizes.closed_w) / 28.).clamp(0., 1.));
	let tokens = &cx.look().tokens;
	let bar = tokens.bar;
	let well = find_well(field, well_w, (find_op, tone), cx);
	if growing.is_some() && tail_room <= 0.5 {
		return h_flex().flex_none().items_center().child(well).into_any_element();
	}

	let square = |thing: &str, icon: IconName, tip: &'static str| bar_tile::icon("head", thing, icon, tip, cx);
	let (said, steps) = match find.found.clone() {
		Some(Found { said, step }) => {
			// A count that comes or goes beside an open field shows as its own room opens; as Find
			// closes it fades with the rest.
			let said_op = match growing {
				Some(_) if !closing => tone * reveal_opacity(tail_room, 3. * (sizes.square + bar_tile::GAP), sizes.said_w.max(1.)),
				_ => tone,
			};
			let (back, ahead) = (step.clone(), step);
			let keys = [
				div().flex_none().opacity(tone).child(square("find-before", IconName::ChevronUp, "Place before").on_click(move |_, window, cx| back(false, window, cx))),
				div().flex_none().opacity(tone).child(square("find-after", IconName::ChevronDown, "Place after").on_click(move |_, window, cx| ahead(true, window, cx))),
			];
			(
				said.map(|said| {
					div()
						.flex_none()
						.min_w(px(SAID_LEAST))
						.px(px(SAID_PAD))
						.opacity(said_op)
						.child(Words::new(said, Role::Count, bar.ink).fixed().named("head", "found"))
				}),
				Some(keys),
			)
		}
		None => (None, None),
	};
	let close = find.on_close.clone();
	let close_el = div().flex_none().opacity(tone).child(square("find-close", IconName::Close, "Close find").on_click(move |_, window, cx| close(window, cx)));

	if growing.is_none() {
		return h_flex()
			.flex_none()
			.items_center()
			.gap(px(bar_tile::GAP))
			.child(well)
			.children(said)
			.children(steps.into_iter().flatten())
			.child(close_el)
			.into_any_element();
	}

	let tail_inner = h_flex()
		.absolute()
		.right_0()
		.top_0()
		.bottom_0()
		.items_center()
		.gap(px(bar_tile::GAP))
		.pl(px(bar_tile::GAP))
		.children(said)
		.children(steps.into_iter().flatten())
		.child(close_el);
	let tail = clipping(div(), "bar-find-tail").relative().flex_none().w(px(tail_room)).h(tokens.size.bar_tile_h()).child(tail_inner).test_support();
	h_flex().flex_none().items_center().child(well).child(tail).into_any_element()
}

/// How far open Find's room is on its way, 0 at the key's width and 1 at the open field's, and
/// whether it is shutting. It opens to the field with its keys, the count coming later with a
/// word. At rest it is open.
fn room_share(sizes: FindSizes, growing: Option<f32>, window: &mut Window, cx: &mut App) -> (f32, bool) {
	let open_w = sizes.field_w + sizes.tail_w;
	let width = growing.unwrap_or(open_w);
	let way = window.use_keyed_state(ElementId::Name("head:find-way".into()), cx, |_, _| Way::default());
	let was = *way.read(cx);
	// Two draws of one frame see the same width, which keeps the way it had.
	let closing = if width < was.width - 0.01 {
		true
	} else if width > was.width + 0.01 {
		false
	} else {
		was.closing
	};
	way.update(cx, |way, _| *way = Way { width, closing });
	let full = open_w - sizes.said_slot();
	(((width - sizes.closed_w) / (full - sizes.closed_w).max(1.)).clamp(0., 1.), closing)
}
