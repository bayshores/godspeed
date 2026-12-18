//! The writing row Ask and the lesson share: a notched well holding the writing box, a row of keys
//! under the box (the box's `+` and one leading key at the left, the page's keys at the right), and
//! one notched error well above it with an optional retry key. The row glides as it grows or
//! shrinks. The pages pass their own keys; this file knows no page.

use std::rc::Rc;

use gpui_kit::base::Interpolate as _;
use gpui_kit::component::{Size, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Empty, Entity, Pixels, SharedString, TestSupportExt as _, Window, div, px};

use crate::kit::keys::{Key, KeyKind};
use crate::kit::pixel;
use crate::kit::pixel_icon::{PixelGlyph, PixelIcon};
use crate::kit::words::{Role, Words};
use crate::kit::{ctl, reg};
use crate::look::ActiveLook as _;
use crate::look::compose::is_short;
use crate::motion::glide::{comes_and_goes, glide};
use crate::motion::swap::Swap;
use crate::motion::{self, Travel};
use crate::writing::WritingBox;

/// What a key of the row does when pressed.
pub(crate) type OnPress = Rc<dyn Fn(&mut Window, &mut App)>;

/// One key of the row, named `ctl:<page>:<thing>`.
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

/// The writing row of `row.page`.
pub(crate) fn writing_row(row: WritingRow, window: &mut Window, cx: &mut App) -> AnyElement {
	let WritingRow { page, writing, leading, trailing, failure, dim, allow_one_row, framed } = row;
	let error = failure.map(|failure| error_well(page, failure, window, cx));
	let empty = !writing.read(cx).has_text(cx) && !writing.read(cx).has_files();
	let one_row = empty && is_short(window) && allow_one_row;
	let attach = attach_key(page, &writing, window, cx);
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
	let field = div()
		.id(ctl(page, "writing"))
		.ml(-Size::Medium.input_px())
		.when(one_row, |field| field.flex_1().min_w(px(160.)))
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
		.when(framed > 0., |well| well.child(pixel::notched_backdrop(tokens.surface.hover.opacity(framed), None)))
		// The same inset on every side, the panel's corner less the keys': when the panel frames the
		// row alone, the keys' corners run parallel to its own.
		.p(tokens.glass.panel.radius - tokens.radius.key)
		.gap(px(8.))
		.when(dim, |el| el.opacity(0.55))
		.child(field)
		.child(controls)
		.test_support();
	let column = v_flex().w_full().gap(px(10.)).children(error).child(well);
	// The row keeps its height in a column that caps its own; what is above it gives way.
	div().w_full().flex_none().child(glide(&format!("{page}:writing"), column, window, cx)).into_any_element()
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
	comes_and_goes(&format!("{page}:attach"), allowed, KEYS_GAP, key, window, cx)
}

/// A key of the writing row. Bright, it is the lit tile in a space (a solid fill reads as the lit
/// tile on glass) and a plain tile outside one, its words full words either way.
pub(crate) fn space_row_key(page: &str, key: RowKey, space_color: Option<usize>, window: &mut Window, cx: &mut App) -> AnyElement {
	faded_key(page, key, false, space_color, window, cx)
}

/// The box's Send key, which comes only once there is something to send. Until then a lit Send's
/// room stays empty, so nothing beside it moves when words typed bring it in; one that comes
/// switched off, or as Study file, is a little narrower or wider, and its room glides there. It
/// goes as it last stood, taking no press, and new words slide in as the old ones go.
pub(crate) fn send_key(page: &str, key: RowKey, nothing_to_send: bool, space_color: Option<usize>, window: &mut Window, cx: &mut App) -> AnyElement {
	let (key_mv, swap_mv) = (cx.look().moves.key, cx.look().moves.next);
	let thing = key.thing;
	let (shown, kept, swap) = window.with_element_namespace(ctl(page, thing), |window| {
		let shown = motion::to("shown", if nothing_to_send { 0. } else { 1. }, key_mv, Travel::Tone, window, cx);
		let kept = window.use_keyed_state("kept", cx, |_, _| None::<(SharedString, bool, bool)>);
		let swap = window.use_keyed_state("words", cx, |_, _| Swap::new(key.words.clone()));
		(shown, kept, swap)
	});
	let going = nothing_to_send;
	let kept_now = kept.read(cx).clone();
	let key = match kept_now {
		Some((words, bright, off)) if going => RowKey { words, bright, off, ..key },
		_ => {
			if !going {
				kept.update(cx, |kept, _| *kept = Some((key.words.clone(), key.bright, key.off)));
			}
			key
		}
	};
	let drawn = swap.update(cx, |swap, cx| {
		if *swap.shown() != key.words {
			if shown > 0. { swap.swap_to(key.words.clone(), cx) } else { swap.renew(key.words.clone()) }
		}
		swap.drawn(swap_mv, window, cx)
	});
	let body = if shown <= 0. {
		// Unseen words of no name, so neither tests nor VoiceOver find a key there.
		let tokens = &cx.look().tokens;
		let words = Words::new(drawn.content, Role::MainKey, tokens.text.on_main);
		div().flex().flex_none().items_center().h(tokens.size.key).px(tokens.space.key_side).invisible().child(words)
	} else {
		let made = faded_key(page, RowKey { words: drawn.content, ..key }, false, space_color, window, cx);
		let made = div().flex_none().relative().left(drawn.off.0).top(drawn.off.1).opacity(shown * drawn.opacity).child(made);
		if going { motion::inert(made) } else { made }
	};
	comes_and_goes(&format!("{page}:{thing}"), true, KEYS_GAP, body, window, cx).unwrap_or_else(|| Empty.into_any_element())
}

fn error_well(page: &str, failure: Failure, window: &mut Window, cx: &mut App) -> AnyElement {
	let retry = failure.retry.map(|key| faded_key(page, key, true, None, window, cx));
	let tokens = &cx.look().tokens;
	h_flex()
		.id(reg(&format!("{page}:error")))
		.relative()
		.w_full()
		.items_center()
		.gap(px(12.))
		.px(px(14.))
		.py(px(10.))
		.child(pixel::notched_backdrop(tokens.surface.hover, None))
		.child(div().flex_1().min_w_0().child(Words::new(failure.sentence, Role::Ui, tokens.error_ink()).named(page, "error").wraps()))
		.children(retry)
		.test_support()
		.into_any_element()
}

/// A plate key, or the bright tile while `key.bright`. Between the two the tile's fill and the
/// plate under it cross-fade, so the bright fill leaves one key as it reaches the next.
fn faded_key(page: &str, key: RowKey, small: bool, space_color: Option<usize>, window: &mut Window, cx: &mut App) -> AnyElement {
	let RowKey { thing, words, bright, off, on_press } = key;
	let id = ctl(page, thing);
	let focus_mv = cx.look().moves.focus;
	let lit = window.with_element_namespace(id.clone(), |window| motion::to("bright", if bright { 1. } else { 0. }, focus_mv, Travel::Tone, window, cx)).clamp(0., 1.);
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
	let made = made.fill_share(if tile { lit } else { 1. }).disabled(off).child(Words::new(words, role, ink).named(page, thing));
	let made = if off { made } else { made.on_click(move |_, window, cx| on_press(window, cx)) };
	let fading = 1. - lit;
	let under = (tile && lit < 1.).then(|| {
		div().absolute().top_0().left_0().right_0().bottom_0().child(pixel::key_backdrop(tokens.glass.tile.fill.opacity(fading), tokens.radius.key))
	});
	// The tile and the plate keep their own key state, so neither's fill tween starts from the other's color.
	div().id(if tile { "tile" } else { "plate" }).relative().flex_none().children(under).child(made).into_any_element()
}
