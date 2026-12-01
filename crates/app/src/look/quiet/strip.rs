//! `v0.6.83` Right-Edge Teacher Strip (`reg:strip`): pure bar-dark `28 px` strip down the right
//! edge under the top bar, zero left border, `8×8 px` stepped concave top-left corner nook,
//! `28 → 34 px` hover widen (`110 ms`) when closed/unpeeked, `PixelIcon::Chevron` beckoning left
//! every 4 s stepped when idle outside lessons (and 0.72 s on hover), breathing status square
//! (`1.6 s` `1.0 ↔ 0.35`) when working, vertical teacher name down the strip, notice-arrival
//! double highlight flash (`1.2 s` stepped), and hover/click Peek slide-out.

use std::rc::Rc;
use std::time::Duration;

use gpui_kit::base::Selectable as _;
use gpui_kit::component::v_flex;
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Context, ElementId, Hsla, Task, TestSupportExt as _, Window, div, px};

use crate::frame::Frame;
use crate::kit::keys::{Key, KeyKind};
use crate::kit::pixel::{self, NOOK_SIZE, NookKind};
use crate::kit::pixel_icon::{PixelGlyph, PixelIcon};
use crate::kit::popup::OnAction;
use crate::kit::teacher_popover::{count_items, dismiss_peek, is_peek_shown, on_strip_hover, teacher_popover};
use crate::kit::words::{Role, Words};
use crate::kit::{ctl, reg_fills};
use crate::look::ActiveLook as _;
use crate::look::compose::FrameParts;
use crate::look::moves::{Curve, Move};
use crate::motion::moment::Moment;
use crate::motion::{self, Travel};
use crate::pages::Place;
use crate::pages::activity::Doing;

const FLASH_MS: u64 = 1200;

#[derive(Clone, Copy, PartialEq, Eq)]
enum ArrowMode {
	Still,
	Beckon,
	Hover,
}

/// Timer-driven strip state so idle beckoning and hover stepping never request idle animation frames.
struct StripState {
	hovered: bool,
	arrow_mode: ArrowMode,
	arrow_step: u8,
	working: bool,
	pulse_step: u8,
	last_count: Option<usize>,
	flash_at: Option<Moment>,
	_arrow_task: Task<()>,
	_pulse_task: Task<()>,
}

impl Default for StripState {
	fn default() -> Self {
		StripState {
			hovered: false,
			arrow_mode: ArrowMode::Still,
			arrow_step: 0,
			working: false,
			pulse_step: 0,
			last_count: None,
			flash_at: None,
			_arrow_task: Task::ready(()),
			_pulse_task: Task::ready(()),
		}
	}
}

impl StripState {
	fn sync_arrow(&mut self, mode: ArrowMode, cx: &mut Context<Self>) {
		if self.arrow_mode == mode {
			return;
		}
		self.arrow_mode = mode;
		self.arrow_step = 0;
		self._arrow_task = match mode {
			ArrowMode::Still => Task::ready(()),
			ArrowMode::Beckon => cx.spawn(async move |this, cx| {
				loop {
					cx.background_executor().timer(Duration::from_millis(3280)).await;
					if this.update(cx, |s, cx| { s.arrow_step = 1; cx.notify(); }).is_err() { break; }
					cx.background_executor().timer(Duration::from_millis(240)).await;
					if this.update(cx, |s, cx| { s.arrow_step = 2; cx.notify(); }).is_err() { break; }
					cx.background_executor().timer(Duration::from_millis(240)).await;
					if this.update(cx, |s, cx| { s.arrow_step = 1; cx.notify(); }).is_err() { break; }
					cx.background_executor().timer(Duration::from_millis(240)).await;
					if this.update(cx, |s, cx| { s.arrow_step = 0; cx.notify(); }).is_err() { break; }
				}
			}),
			ArrowMode::Hover => cx.spawn(async move |this, cx| {
				loop {
					cx.background_executor().timer(Duration::from_millis(240)).await;
					if this.update(cx, |s, cx| { s.arrow_step = (s.arrow_step + 1) % 3; cx.notify(); }).is_err() { break; }
				}
			}),
		};
	}

	fn sync_working(&mut self, working: bool, cx: &mut Context<Self>) {
		if self.working == working {
			return;
		}
		self.working = working;
		self.pulse_step = 0;
		self._pulse_task = if working {
			cx.spawn(async move |this, cx| {
				loop {
					cx.background_executor().timer(Duration::from_millis(400)).await;
					if this.update(cx, |s, cx| { s.pulse_step = (s.pulse_step + 1) % 4; cx.notify(); }).is_err() { break; }
				}
			})
		} else {
			Task::ready(())
		};
	}

	fn sync_count(&mut self, count: usize, cx: &App) {
		if let Some(prev) = self.last_count
			&& count > prev
		{
			self.flash_at = Some(Moment::now(cx));
		}
		self.last_count = Some(count);
	}
}

fn doing_square(doing: &Doing, cx: &App) -> Hsla {
	let bar = cx.look().tokens.bar;
	match doing {
		Doing::Idle => bar.muted,
		Doing::Working(_) | Doing::YourTurn => bar.ink,
		Doing::NeedsYou => bar.soon,
	}
}

/// Vertical teacher name stacked down the 28 px right strip in crisp monospace glyphs.
fn vertical_name(name: &str, color: Hsla, font: &'static str) -> AnyElement {
	let letters: Vec<AnyElement> = name
		.chars()
		.take(16)
		.map(|ch| {
			let glyph = if ch == ' ' { "\u{00a0}".to_owned() } else { ch.to_string() };
			div().font_family(font).text_size(px(11.)).line_height(px(12.)).text_color(color).child(glyph).into_any_element()
		})
		.collect();
	v_flex().w_full().min_h_0().flex_shrink(1.).items_center().overflow_hidden().children(letters).into_any_element()
}

fn strip_toggle(parts: &FrameParts, (open, on_press): (bool, OnAction), sq_color: Hsla, arrow_dx: gpui_kit::Pixels, mono_font: &'static str, cx: &App) -> Key {
	let bar = cx.look().tokens.bar;
	let arrow_deg = if open { 0 } else { 180 };
	let status_tip = match &parts.doing {
		Doing::Idle => format!("{} — Activity", parts.teacher),
		Doing::Working(Some(step)) => format!("{} — {step}", parts.teacher),
		Doing::Working(None) => format!("{} — Working", parts.teacher),
		Doing::YourTurn => format!("{} — your turn", parts.teacher),
		Doing::NeedsYou => format!("{} — needs you", parts.teacher),
	};
	let flag = match &parts.doing {
		Doing::NeedsYou => Some(("!", bar.highlight, bar.ink)),
		Doing::YourTurn => Some(("•", bar.highlight, bar.ink)),
		Doing::Idle | Doing::Working(_) => None,
	};
	// It fills the strip down to the peek's key, so a press anywhere on the strip opens or closes
	// the panel, as Tauri's strip is one button.
	let mut toggle = Key::new(ctl("nav", "teacher"), KeyKind::Bar)
		.w_full()
		.flex_1()
		.min_h_0()
		.py(px(12.))
		.corner(px(0.))
		.flex_col()
		.justify_start()
		.gap(px(10.))
		.selected(open)
		.tip(status_tip);
	if !open {
		toggle = toggle
			.child(div().size(px(8.)).flex_none().bg(sq_color))
			.child(vertical_name(parts.teacher.as_ref(), bar.ink, mono_font));
	}
	toggle
		.child(div().relative().left(arrow_dx).flex().items_center().justify_center().child(PixelIcon::new(PixelGlyph::Chevron).rotate(arrow_deg).color(bar.ink)))
		.children(flag.map(|(glyph, bg, fg)| {
			div().w(px(20.)).py(px(4.)).flex().justify_center().bg(bg).child(Words::new(glyph, Role::Small, fg).named("strip", "flag"))
		}))
		.on_click(move |_, window, cx| on_press(window, cx))
}

/// Draws the 28 px Right-Edge Teacher Strip down the right edge under the top bar.
pub(super) fn strip(parts: &FrameParts, window: &mut Window, cx: &mut App) -> AnyElement {
	let state = window.use_keyed_state(ElementId::Name("strip-state".into()), cx, |_, _| StripState::default());
	let open = parts.activity.is_open();
	let in_lesson = matches!(parts.place, Place::SavedLesson(_));
	let working = matches!(parts.doing, Doing::Working(_));
	let reduced = cx.reduce_motion();
	let badge_count = count_items(&parts.teacher_popover);
	let hovered = state.read(cx).hovered;
	let desired_mode = if reduced || open {
		ArrowMode::Still
	} else if hovered {
		ArrowMode::Hover
	} else if !in_lesson {
		ArrowMode::Beckon
	} else {
		ArrowMode::Still
	};
	state.update(cx, |s, cx| {
		s.sync_arrow(desired_mode, cx);
		s.sync_working(working && !reduced, cx);
		s.sync_count(badge_count, cx);
	});
	let (arrow_step, pulse_step, flash_at) = {
		let s = state.read(cx);
		(s.arrow_step, s.pulse_step, s.flash_at)
	};
	let flash_lit = if let Some(at) = flash_at {
		let t = at.at(Move::ms(FLASH_MS, Curve::Linear), Duration::ZERO, Travel::Tone, window, cx);
		if t >= 1. {
			state.update(cx, |s, _| s.flash_at = None);
			false
		} else {
			t < 0.25 || (0.5..0.75).contains(&t)
		}
	} else {
		false
	};
	let peek_shown = is_peek_shown(cx);
	let (strip_w, bar, mono_font, hover_mv) = {
		let look = cx.look();
		(look.tokens.size.strip_w, look.tokens.bar, look.tokens.fonts.mono, look.moves.hover.enter)
	};
	let target_w = if hovered && !open && !peek_shown { strip_w + px(6.) } else { strip_w };
	let cur_w = window.with_element_namespace("strip-anim", |window| motion::to("width", target_w, hover_mv, Travel::Place, window, cx));
	let pulse_op = if working && !reduced {
		match pulse_step {
			1 | 3 => 0.68,
			2 => 0.35,
			_ => 1.,
		}
	} else {
		1.
	};
	let sq_color = doing_square(&parts.doing, cx).opacity(pulse_op);
	let arrow_dx = match arrow_step {
		1 => px(-2.),
		2 => px(-4.),
		_ => px(0.),
	};
	if open {
		dismiss_peek(window, cx);
	}
	// One press for the whole strip, as Tauri's strip is one button.
	let on_press: OnAction = {
		let frame = parts.frame.clone();
		Rc::new(move |_, cx| frame.update(cx, Frame::toggle_activity))
	};
	let toggle = strip_toggle(parts, (open, on_press.clone()), sq_color, arrow_dx, mono_font, cx);
	let has_items = parts.teacher_popover.has_items();
	let peek = (has_items && !open).then(|| teacher_popover(&parts.frame, &parts.teacher_popover, (flash_lit, on_press), window, cx));
	let hover_state = state.clone();
	let parent = window.current_view();

	v_flex()
		.id(reg_fills("strip", "pins the teacher toggle at top and peek trigger at foot"))
		.relative()
		.w(cur_w)
		.h_full()
		.flex_none()
		.px(px(2.))
		.py(px(4.))
		.items_center()
		.bg(bar.fill)
		.on_hover(move |over, window, cx| {
			if hover_state.read(cx).hovered != *over {
				hover_state.update(cx, |s, cx| {
					s.hovered = *over;
					cx.notify();
				});
				cx.notify(parent);
			}
			on_strip_hover(*over, has_items && !open, window, cx);
		})
		.child(div().absolute().top_0().left(px(-NOOK_SIZE)).child(pixel::nook(NookKind::TopRight, bar.fill)))
		.child(toggle)
		.children(peek)
		.test_support()
		.into_any_element()
}
