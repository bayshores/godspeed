//! The writing row Ask and the lesson share: a dark glass well holding the writing box, a row of keys
//! under the box (the box's `+` and one leading key at the left, the page's keys at the right), and
//! one error well above it with an optional retry key. The row glides as it grows or
//! shrinks. The pages pass their own keys; this file knows no page.

use std::rc::Rc;
use std::time::Duration;

use gpui_kit::base::Interpolate as _;
use gpui_kit::component::{Size, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, ElementId, Entity, Focusable as _, Pixels, SharedString, TestSupportExt as _, Window, div, px};

use crate::kit::keys::{DISABLED, Key, KeyKind};
use crate::kit::pixel_icon::{PixelGlyph, PixelIcon};
use crate::kit::sheet::inset;
use crate::kit::words::{Role, Words};
use crate::kit::{ctl, field, glass, reg};
use crate::look::ActiveLook as _;
use crate::look::compose::is_short;
use crate::look::glass::Glass;
use crate::motion::glide::{comes_and_goes, glide, glide_open_held};
use crate::motion::moment::Moment;
use crate::motion::swap::Swap;
use crate::motion::{self, Travel};
use crate::writing::WritingBox;

/// What a key of the row does when pressed.
pub(crate) type OnPress = Rc<dyn Fn(&mut Window, &mut App)>;

/// One key of the row, named `ctl:<page>:<thing>`.
#[derive(Clone)]
pub(crate) struct RowKey {
	pub(crate) thing: &'static str,
	pub(crate) words: SharedString,
	/// The row's one bright key. Its fill fades in and out, so the bright fill moves between keys.
	pub(crate) bright: bool,
	/// Shown, and not pressable.
	pub(crate) off: bool,
	pub(crate) on_press: OnPress,
}

/// A failure shown over the row: its sentence, and the key that tries again.
#[derive(Clone)]
pub(crate) struct Failure {
	pub(crate) sentence: SharedString,
	pub(crate) retry: Option<RowKey>,
}

pub(crate) struct WritingRow {
	pub(crate) page: &'static str,
	/// The writing box.
	pub(crate) writing: Entity<WritingBox>,
	pub(crate) leading: Option<AnyElement>,
	/// The keys at the right, in order; a page may put a line that gives way first among them.
	pub(crate) trailing: Vec<AnyElement>,
	pub(crate) failure: Option<Failure>,
	/// The agent cannot run, so the row is dimmed.
	pub(crate) dim: bool,
	/// Whether an empty box in a short window may collapse onto one row beside the keys.
	pub(crate) allow_one_row: bool,
	/// How much of its own frame the well draws: 1, or 0 where the surface under it is its frame.
	pub(crate) framed: f32,
}

/// The room between the row's keys.
pub(crate) const KEYS_GAP: Pixels = px(8.);

/// The least room the words stand in, whatever the text size, so the box is never too short to press.
const WORDS_H: Pixels = px(44.);

/// The writing row of `row.page`.
pub(crate) fn writing_row(row: WritingRow, window: &mut Window, cx: &mut App) -> AnyElement {
	let WritingRow { page, writing, leading, trailing, failure, dim, allow_one_row, framed } = row;
	let error = failure_well(page, failure, window, cx);
	let empty = !writing.read(cx).has_text(cx) && !writing.read(cx).has_files();
	let one_row = empty && is_short(window) && allow_one_row;
	let attach = attach_key(page, &writing, window, cx);
	let focused = writing.read(cx).input().read(cx).focus_handle(cx).is_focused(window);
	let radius = cx.look().tokens.glass.well.radius;
	let ground = field::typing_glass(ctl(page, "writing"), focused, radius, window, cx);
	let ground = Glass { fill: ground.fill.opacity(framed), rim: ground.rim.map(|rim| rim.faded(framed)), ..ground };
	let tokens = &cx.look().tokens;
	let controls = if one_row {
		h_flex().min_h(px(40.)).flex_shrink(1.).min_w_0().items_center().gap(KEYS_GAP).children(attach).children(leading).children(trailing)
	} else if attach.is_some() || leading.is_some() {
		h_flex()
			.min_h(px(40.))
			.flex_none()
			.w_full()
			.min_w_0()
			.flex_wrap()
			.items_center()
			.justify_between()
			.gap_x(KEYS_GAP)
			.gap_y(px(6.))
			.child(h_flex().items_center().gap(KEYS_GAP).children(attach).children(leading))
			.child(h_flex().min_w_0().flex_shrink(1.).items_center().gap(KEYS_GAP).children(trailing))
	} else {
		h_flex().min_h(px(40.)).flex_none().w_full().min_w_0().flex_wrap().items_center().justify_end().gap_x(KEYS_GAP).gap_y(px(6.)).children(trailing)
	};
	// The text field pads its words as gpui's medium input does; pulled out by as much, they start
	// on the keys' left edge, and over keys of their own the row's inset above them. Beside the keys
	// they stay centered on them and clear of them.
	let field = field::focused_by_press(div().id(ctl(page, "writing")), writing.read(cx).input())
		.flex()
		.flex_col()
		.min_h(WORDS_H)
		.ml(-Size::Medium.input_px())
		.when(one_row, |field| field.flex_1().min_w(px(160.)).justify_center())
		.when(!one_row, |field| field.mr(-Size::Medium.input_px()).mt(-Size::Medium.input_py()))
		.child(writing)
		.test_support();
	let well = div()
		.id(reg(&format!("{page}:writing")))
		.relative()
		.w_full()
		.flex_none()
		.flex()
		.when(one_row, |well| well.flex_row().items_center())
		.when(!one_row, |well| well.flex_col())
		.when(framed > 0., |well| well.child(glass::backdrop(ground)))
		// The same inset on every side, the panel's corner less the keys': when the panel frames the
		// row alone, the keys' corners run parallel to its own.
		.p(tokens.glass.panel.radius - tokens.radius.key)
		.gap(px(8.))
		.when(dim, |el| el.opacity(0.55))
		.child(field)
		.child(controls)
		.test_support();
	// The row keeps its height in a column that caps its own; what is above it gives way.
	v_flex().w_full().flex_none().child(error).child(glide(&format!("{page}:writing"), well, window, cx)).into_any_element()
}

/// The `+` that adds pictures or PDFs to the box, coming and going as the box takes them, named by
/// its page.
fn attach_key(page: &str, writing: &Entity<WritingBox>, window: &mut Window, cx: &mut App) -> Option<AnyElement> {
	let allowed = writing.read(cx).attach_allowed();
	let tokens = &cx.look().tokens;
	let picker = writing.clone();
	let key = Key::new(ctl(page, "attach"), KeyKind::Tile)
		.size(tokens.size.key)
		.justify_center()
		.tip("Add pictures or PDFs")
		.child(PixelIcon::new(PixelGlyph::Plus).color(tokens.text.two))
		.on_click(move |_, _, cx| picker.update(cx, WritingBox::open_picker));
	comes_and_goes(&format!("{page}:attach"), allowed, KEYS_GAP, Some(key.into_any_element()), window, cx)
}

/// A key of the writing row. Bright, it is the lit tile in a space (a solid fill reads as the lit
/// tile on glass) and a plain tile outside one, its words full words either way. One `going` takes
/// no press and reads as off, looking as it is.
pub(crate) fn space_row_key(page: &str, key: RowKey, going: bool, space_color: Option<usize>, window: &mut Window, cx: &mut App) -> AnyElement {
	faded_key(page, key, false, going, space_color, window, cx)
}

/// The box's Send key, which comes only once there is something to send: its room glides open as
/// it fades in, so the keys before it slide aside, and shut as it fades out, as it last stood and
/// taking no press. One that comes switched off, or as Study file, is a little narrower or wider,
/// and its room glides there; new words slide in as the old ones go.
pub(crate) fn send_key(page: &str, key: RowKey, nothing_to_send: bool, space_color: Option<usize>, window: &mut Window, cx: &mut App) -> Option<AnyElement> {
	let (key_mv, swap_mv) = (cx.look().moves.key, cx.look().moves.next);
	let thing = key.thing;
	let now = (!nothing_to_send).then(|| (key.words.clone(), key.bright, key.off));
	// `shown` follows the same move as the room's fade, so words change unseen while it is gone.
	let (shown, last, swap) = window.with_element_namespace(ctl(page, thing), |window| {
		let shown = motion::to("shown", if nothing_to_send { 0. } else { 1. }, key_mv, Travel::Tone, window, cx);
		let last = motion::held("send", now, window, cx);
		let swap = window.use_keyed_state("words", cx, |_, _| Swap::new(key.words.clone()));
		(shown, last, swap)
	});
	let key = match last {
		Some((words, bright, off)) if nothing_to_send => RowKey { words, bright, off, ..key },
		_ => key,
	};
	let drawn = swap.update(cx, |swap, cx| {
		if *swap.shown() != key.words {
			if shown > 0. { swap.swap_to(key.words.clone(), cx) } else { swap.renew(key.words.clone()) }
		}
		swap.drawn(swap_mv, window, cx)
	});
	let made = faded_key(page, RowKey { words: drawn.content, ..key }, false, nothing_to_send, space_color, window, cx);
	let body = div().flex_none().relative().left(drawn.off.0).top(drawn.off.1).opacity(drawn.opacity).child(made).into_any_element();
	comes_and_goes(&format!("{page}:{thing}"), !nothing_to_send, KEYS_GAP, Some(body), window, cx)
}

/// The failure over the row, in a well that glides open above it, its words fading in, and shut
/// again. Leaving, it keeps its last words, which the glide fades, inert.
fn failure_well(page: &str, failure: Option<Failure>, window: &mut Window, cx: &mut App) -> AnyElement {
	// The gap under it is inside its glide, so it opens and shuts with it.
	glide_open_held(
		&format!("{page}:error"),
		failure,
		|failure, window, cx| {
			let came = Moment::first_drawn(ElementId::Name(format!("{page}:failure-came").into()), window, cx);
			let shown = came.at(cx.look().moves.key, Duration::ZERO, Travel::Tone, window, cx);
			div().w_full().pb(px(10.)).opacity(shown).child(error_well(page, failure, window, cx)).into_any_element()
		},
		window,
		cx,
	)
}

fn error_well(page: &str, failure: Failure, window: &mut Window, cx: &mut App) -> AnyElement {
	let retry = failure.retry.map(|key| faded_key(page, key, true, false, None, window, cx));
	let tokens = &cx.look().tokens;
	inset(cx)
		.id(reg(&format!("{page}:error")))
		.flex()
		.w_full()
		.items_center()
		.gap(px(12.))
		.px(px(14.))
		.py(px(10.))
		.child(div().flex_1().min_w_0().child(Words::new(failure.sentence, Role::Ui, tokens.error_ink()).named(page, "error").wraps()))
		.children(retry)
		.test_support()
		.into_any_element()
}

/// A plate key, or the bright tile while `key.bright`. Between the two the tile's fill and the
/// plate under it cross-fade, so the bright fill leaves one key as it reaches the next.
fn faded_key(page: &str, key: RowKey, small: bool, going: bool, space_color: Option<usize>, window: &mut Window, cx: &mut App) -> AnyElement {
	let RowKey { thing, words, bright, off, on_press } = key;
	let id = ctl(page, thing);
	let (focus_mv, key_mv) = (cx.look().moves.focus, cx.look().moves.key);
	// Both live here, above the tile and the plate, so neither starts again as the key turns from one to the other.
	let (lit, dim) = window.with_element_namespace(id.clone(), |window| {
		let lit = motion::to("bright", if bright { 1. } else { 0. }, focus_mv, Travel::Tone, window, cx).clamp(0., 1.);
		let dim = motion::to("off", if off { DISABLED } else { 1. }, key_mv, Travel::Tone, window, cx);
		(lit, dim)
	});
	let tokens = &cx.look().tokens;
	let tile = lit > 0.;
	let custom_fill = space_color.map(|idx| tokens.spaces[idx % tokens.spaces.len()].fill);
	let ink = tokens.text.one.interpolate(&tokens.text.on_main, lit);
	let role = if lit >= 0.5 { Role::MainKey } else { Role::Key };
	let mut made = Key::new(id, KeyKind::Tile);
	if tile
		&& let Some(fill) = custom_fill
	{
		made = made.fill(fill);
	}
	let made = if small { made.snug() } else { made.h(tokens.size.key).px(tokens.space.key_side) };
	let made = made.fill_share(if tile { lit } else { 1. }).disabled(off || going).dims(dim).child(Words::new(words, role, ink).named(page, thing));
	let made = if off || going { made } else { made.on_click(move |_, window, cx| on_press(window, cx)) };
	let fading = 1. - lit;
	let plate = crate::look::glass::Glass { radius: tokens.radius.key, ..tokens.glass.tile };
	let under = (tile && lit < 1.).then(|| div().absolute().inset_0().opacity(fading).child(crate::kit::glass::backdrop(plate)));
	// The tile and the plate keep their own key state, so neither's fill tween starts from the other's color.
	div().id(if tile { "tile" } else { "plate" }).relative().flex_none().children(under).child(made).into_any_element()
}
