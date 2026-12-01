//! `v0.6.83` Ask page: `.lh-page` (`max_w 1460`, `pt 24`, `pb 18`) with Chats `.lh-sheet` card
//! beside centered `820 px` chat column (aligned top & bottom), centered NewChat group (field +
//! Try asking notched chips + All ideas columns), right-aligned learner plates (`<= 82%`), open
//! teacher prose, desk steps & Plan Cards, `Skip, start the lesson`, and pinned `WritingRow`.

use std::time::Duration;

use gpui_kit::assets::IconName;
use gpui_kit::component::{Icon, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Entity, TestSupportExt as _, Window, div, px, relative};

use super::ask_chats::chats_column;
use super::ask_ideas::{ideas_popup, try_asking};
use super::ask_setup::setup_foot;
use crate::derive::talk::SKIP_LINE;
use crate::frame::go_to;
use crate::kit::ask::PAGE;
use crate::kit::ask::approval::desk_block;
use crate::kit::ask::writing::writing_row;
use crate::kit::keys::{Key, KeyKind};
use crate::kit::scroll_edges::with_edge_fades;
use crate::kit::sheet::sheet;
use crate::kit::words::{Role, Words};
use crate::kit::{ctl, reg, reg_fills};
use crate::look::ActiveLook as _;
use crate::look::compose::Room;
use crate::look::moves::{Curve, Move};
use crate::motion::Travel;
use crate::motion::moment::Moment;
use crate::pages::Place;
use crate::pages::ask::{AskModel, AskThreadItem};
use crate::kit::pixel_icon::{PixelGlyph, PixelIcon};

const SPLIT_AT: f32 = 762.;
const WIDE_SIDE_AT: f32 = 1200.;
const SIDE_STANDARD: f32 = 280.;
const SIDE_WIDE: f32 = 340.;
const THREAD_MAX_W: f32 = 820.;

/// Scales the Ask writing-row glide duration (`110–320 ms`) by vertical travel distance (`dy`).
pub(crate) fn glide_duration_ms(distance: f32) -> u64 {
	let share = (distance.abs() / 420.).clamp(0., 1.);
	(110. + share * 210.).round() as u64
}

#[derive(Clone, Copy, Default)]
struct WritingGlideState {
	was_new: bool,
	new_row_top: Option<f32>,
	foot_top: Option<f32>,
	active: Option<(f32, Moment, u64)>,
	pending_start: bool,
}

fn glide_state(window: &mut Window, cx: &mut App) -> Entity<WritingGlideState> {
	window.use_keyed_state("ask:writing-glide", cx, |_, _| WritingGlideState::default())
}

/// Renders the `v0.6.83` Ask page for `room`.
pub(crate) fn ask(model: &AskModel, room: Room, window: &mut Window, cx: &mut App) -> AnyElement {
	let glide = glide_state(window, cx);
	let is_new = model.chat_id.is_none();
	let now_moment = Moment::now(cx);
	glide.update(cx, |st, _| {
		if is_new {
			st.was_new = true;
			st.active = None;
			st.pending_start = false;
		} else if st.was_new {
			st.was_new = false;
			if let (Some(from_y), Some(to_y)) = (st.new_row_top, st.foot_top) {
				let dy = from_y - to_y;
				if dy.abs() > 2. {
					st.active = Some((dy, now_moment, glide_duration_ms(dy)));
					st.pending_start = false;
				}
			} else if st.new_row_top.is_some() {
				st.pending_start = true;
			}
		}
	});
	let tokens = &cx.look().tokens;
	let narrow = room.size.width < px(SPLIT_AT);
	let side_w = if room.size.width >= px(WIDE_SIDE_AT) { px(SIDE_WIDE) } else { px(SIDE_STANDARD) };
	let side_pad = tokens.space.page_side.at(room.width);
	let page_max_w = tokens.size.page_max_w + side_pad * 2.;
	let wide_ideas = !narrow && room.size.width >= px(1060.);

	let inner: AnyElement = if narrow {
		if model.chat_id.is_some() {
			chat_column(model, true, window, cx)
		} else {
			v_flex()
				.size_full()
				.gap(px(20.))
				.child(chats_column(model, None, window, cx))
				.child(new_chat_column(model, false, window, cx))
				.into_any_element()
		}
	} else {
		let right = if model.chat_id.is_some() {
			chat_column(model, false, window, cx)
		} else {
			new_chat_column(model, wide_ideas, window, cx)
		};
		h_flex()
			.size_full()
			.gap(px(24.))
			.child(chats_column(model, Some(side_w), window, cx))
			.child(right)
			.into_any_element()
	};

	div()
		.id(reg_fills(&format!("ask:{}", room.width.name()), "pins the Ask writing row at the foot"))
		.size_full()
		.max_w(page_max_w)
		.mx_auto()
		.px(side_pad)
		.pt(px(24.))
		.pb(px(18.))
		.child(inner)
		.test_support()
		.into_any_element()
}

/// Centered NewChat view: `SetupFoot` + `WritingRow` + `TryAsking` ("All ideas" columns).
fn new_chat_column(model: &AskModel, two_col_ideas: bool, window: &mut Window, cx: &mut App) -> AnyElement {
	let setup = setup_foot(model, window, cx);
	let glide = glide_state(window, cx);
	let box_el = div()
		.w_full()
		.on_children_prepainted(move |children, _, cx| {
			if let Some(first) = children.first() {
				let top = f32::from(first.origin.y);
				if glide.read(cx).new_row_top != Some(top) {
					glide.update(cx, |st, _| st.new_row_top = Some(top));
				}
			}
		})
		.child(writing_row(model, None, window, cx));
	let ideas = try_asking(model, two_col_ideas, window, cx);

	let group = v_flex()
		.w_full()
		.max_w(px(THREAD_MAX_W))
		.mx_auto()
		.gap(px(16.))
		.children(setup)
		.child(box_el)
		.child(ideas);

	let centered = v_flex()
		.w_full()
		.min_h_full()
		.justify_center()
		.py(px(20.))
		.child(group);

	let scroll = div()
		.id(reg_fills("scroll:ask:new", "scrolls the new Ask chat and starter ideas"))
		.flex_1()
		.min_h_0()
		.w_full()
		.overflow_y_scroll()
		.child(centered)
		.test_support();

	v_flex().flex_1().min_w_0().min_h_0().h_full().child(scroll).into_any_element()
}

/// Active Ask chat column: optional narrow `< Chats` back key, scrollable thread aligned with the
/// Chats card top, and pinned writing row aligned with the Chats card foot.
fn chat_column(model: &AskModel, narrow: bool, window: &mut Window, cx: &mut App) -> AnyElement {
	let back_row = narrow.then(|| {
		let tokens = &cx.look().tokens;
		h_flex().w_full().flex_none().pb(px(8.)).child(
			Key::new(ctl(PAGE, "back-chats"), KeyKind::Flat)
				.h(tokens.size.small_key)
				.pl(px(0.))
				.pr(px(8.))
				.gap(px(4.))
				.child(PixelIcon::new(PixelGlyph::Chevron).rotate(180).color(tokens.text.two))
				.child(Words::new("Chats", Role::Key, tokens.text.two).named(PAGE, "back-chats"))
				.on_click(go_to(&model.frame, Place::Ask(None), window)),
		)
	});

	let messages: Vec<AnyElement> = model
		.thread
		.iter()
		.enumerate()
		.map(|(at, item)| match item {
			AskThreadItem::You { text, attachments } => learner_plate(text, attachments, at, cx),
			AskThreadItem::Teacher { text } => div()
				.id(reg(&format!("ask:teacher-{at}")))
				.w_full()
				.min_w_0()
				.pl(px(12.))
				.child(text.clone())
				.test_support()
				.into_any_element(),
		})
		.collect();

	let desk_el = model.desk.as_ref().map(|desk| desk_block(model, desk, window, cx));

	let skip_el = (!model.running && model.asks_date).then(|| {
		let ask = model.ask.clone();
		let askable = model.health.askable;
		let tokens = &cx.look().tokens;
		h_flex().w_full().pl(px(12.)).child(
			Key::new(ctl(PAGE, "skip-date"), KeyKind::Plain)
				.h(tokens.size.key)
				.px(tokens.space.key_side)
				.when(!askable, |k| k.opacity(0.45))
				.child(Words::new(SKIP_LINE, Role::Key, tokens.text.one).named(PAGE, "skip-date"))
				.on_click(move |_, _, cx| {
					if askable {
						ask.update(cx, |page, cx| page.skip_date_question(cx));
					}
				}),
		)
	});

	let thread_inner = v_flex()
		.w_full()
		.max_w(px(THREAD_MAX_W))
		.mx_auto()
		.pt(px(20.))
		.pb(px(16.))
		.gap(px(16.))
		.children(messages)
		.children(desk_el)
		.children(skip_el);

	let surface = cx.look().tokens.surface.page;
	let scroll = div()
		.id(reg_fills("scroll:ask:thread", "scrolls the Ask chat thread"))
		.flex_1()
		.min_h_0()
		.w_full()
		.overflow_y_scroll()
		.track_scroll(&model.thread_scroll)
		.child(thread_inner)
		.test_support();
	let thread_area = with_edge_fades(scroll, &model.thread_scroll, surface).flex_1();

	let foot = gliding_foot(model, window, cx);

	v_flex()
		.flex_1()
		.min_w_0()
		.min_h_0()
		.h_full()
		.children(back_row)
		.child(thread_area)
		.child(foot)
		.into_any_element()
}

fn gliding_foot(model: &AskModel, window: &mut Window, cx: &mut App) -> AnyElement {
	let setup = setup_foot(model, window, cx);
	let ideas_trigger = ideas_popup(model, window, cx);
	let box_el = writing_row(model, Some(ideas_trigger), window, cx);

	let glide = glide_state(window, cx);
	let glide_offset = {
		let active = glide.read(cx).active;
		if let Some((dy, started, dur_ms)) = active {
			let mv = Move::ms(dur_ms, Curve::Bezier(0.2, 0., 0., 1.));
			let t = started.at(mv, Duration::ZERO, Travel::Place, window, cx);
			if t >= 1. {
				glide.update(cx, |st, _| st.active = None);
				px(0.)
			} else {
				px(dy * (1. - t))
			}
		} else {
			px(0.)
		}
	};
	let glide_measure = glide.clone();
	v_flex()
		.w_full()
		.max_w(px(THREAD_MAX_W))
		.mx_auto()
		.flex_none()
		.relative()
		.top(glide_offset)
		.pt(px(10.))
		.gap(px(10.))
		.on_children_prepainted(move |children, _, cx| {
			let Some(last) = children.last() else { return };
			let rest_top = f32::from(last.origin.y) - f32::from(glide_offset);
			let should_start = {
				let st = glide_measure.read(cx);
				st.pending_start && st.new_row_top.is_some()
			};
			if should_start {
				glide_measure.update(cx, |st, cx| {
					st.foot_top = Some(rest_top);
					st.pending_start = false;
					if let Some(from_y) = st.new_row_top {
						let dy = from_y - rest_top;
						if dy.abs() > 2. {
							st.active = Some((dy, Moment::now(cx), glide_duration_ms(dy)));
							cx.notify();
						}
					}
				});
			} else if glide_measure.read(cx).foot_top != Some(rest_top) {
				glide_measure.update(cx, |st, _| st.foot_top = Some(rest_top));
			}
		})
		.children(setup)
		.child(box_el)
		.into_any_element()
}

/// Learner message `.lh-sheet` plate aligned to the right edge (`<= 82%` of the column).
fn learner_plate(text: &gpui_kit::SharedString, attachments: &[gpui_kit::SharedString], at: usize, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let files_row = (!attachments.is_empty()).then(|| {
		let chips: Vec<AnyElement> = attachments
			.iter()
			.enumerate()
			.map(|(f_at, name)| {
				h_flex()
					.px(px(8.))
					.py(px(4.))
					.gap(px(6.))
					.rounded(tokens.radius.block)
					.bg(tokens.surface.hover)
					.child(Icon::new(IconName::File).size(px(13.)).text_color(tokens.text.two))
					.child(Words::new(name.clone(), Role::Small, tokens.text.two).named(PAGE, &format!("msg-file-{at}-{f_at}")).cut())
					.into_any_element()
			})
			.collect();
		h_flex().w_full().flex_wrap().gap(px(6.)).children(chips)
	});

	let plate = sheet(None, cx)
		.id(reg(&format!("ask:you-{at}")))
		.max_w(relative(0.82))
		.flex()
		.flex_col()
		.px(px(16.))
		.py(px(12.))
		.gap(px(8.))
		.when(!text.is_empty(), |col| col.child(Words::new(text.clone(), Role::Talk, tokens.text.one).named(PAGE, &format!("you-{at}")).wraps()))
		.children(files_row)
		.test_support();

	h_flex().w_full().justify_end().child(plate).into_any_element()
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn ask_writing_row_glide_scales_smoothly_between_110_and_320_ms() {
		assert_eq!(glide_duration_ms(0.), 110);
		assert_eq!(glide_duration_ms(-210.), 215);
		assert_eq!(glide_duration_ms(-420.), 320);
		assert_eq!(glide_duration_ms(-900.), 320);
	}
}
