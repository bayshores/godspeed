//! Right-Edge Teacher Strip (`reg:strip`): pure bar-dark `28 px` strip down the right edge under
//! the top bar, zero left border, `8×8 px` stepped concave top-left corner nook, `28 → 34 px` hover
//! widen (`110 ms`) when closed/unpeeked, `PixelIcon::Chevron` stepping on hover (and one finite
//! nudge when the teacher needs you), breathing status square (`1.6 s` `1.0 ↔ 0.35`) when working,
//! the teacher's name turned sideways down the strip, notice-arrival double highlight flash (`1.2 s`
//! stepped), and hover/click Peek slide-out.

use std::rc::Rc;
use std::time::Duration;

use gpui_kit::base::Selectable as _;
use gpui_kit::component::v_flex;
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Context, ElementId, Hsla, Task, TestSupportExt as _, Window, div, px};

use crate::frame::Frame;
use crate::kit::keys::{Key, KeyKind};
use crate::kit::outline_text;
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
use crate::pages::activity::Doing;

const FLASH_MS: u64 = 1200;

#[derive(Clone, Copy, PartialEq, Eq)]
enum ArrowMode {
	Still,
	Pulse,
	Hover,
}

/// Timer-driven strip state so hover stepping and a single NeedsYou nudge never request idle animation frames.
struct StripState {
	hovered: bool,
	arrow_mode: ArrowMode,
	arrow_step: u8,
	needs_you_pulsed: bool,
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
			needs_you_pulsed: false,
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
			ArrowMode::Pulse => cx.spawn(async move |this, cx| {
				for (wait_ms, step) in [(0, 1), (240, 2), (240, 1), (240, 0)] {
					if wait_ms > 0 {
						cx.background_executor().timer(Duration::from_millis(wait_ms)).await;
					}
					if this.update(cx, |s, cx| { s.arrow_step = step; cx.notify(); }).is_err() {
						break;
					}
				}
				let _ = this.update(cx, |s, _| {
					if s.arrow_mode == ArrowMode::Pulse {
						s.arrow_mode = ArrowMode::Still;
					}
				});
			}),
			ArrowMode::Hover => cx.spawn(async move |this, cx| {
				loop {
					cx.background_executor().timer(Duration::from_millis(240)).await;
					if this.update(cx, |s, cx| { s.arrow_step = (s.arrow_step + 1) % 3; cx.notify(); }).is_err() { break; }
				}
			}),
		};
	}

	fn sync_doing(&mut self, needs_you: bool, working: bool, (open, reduced): (bool, bool), cx: &mut Context<Self>) {
		if !needs_you {
			self.needs_you_pulsed = false;
		}
		let desired_mode = if reduced || open {
			ArrowMode::Still
		} else if self.hovered {
			ArrowMode::Hover
		} else if needs_you && !self.needs_you_pulsed {
			self.needs_you_pulsed = true;
			ArrowMode::Pulse
		} else if self.arrow_mode == ArrowMode::Pulse {
			ArrowMode::Pulse
		} else {
			ArrowMode::Still
		};
		self.sync_arrow(desired_mode, cx);
		self.sync_working(working && !reduced, cx);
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

/// The teacher's name down the strip, read from the top, in the mono face at Tauri's 13 px. A long
/// name is cut where the strip ends.
fn sideways_name(name: &str, color: Hsla, cx: &mut App) -> AnyElement {
	let word = outline_text::sideways(ElementId::Name("txt:strip:name".into()), name, px(13.), color, cx);
	v_flex().w_full().min_h_0().flex_shrink(1.).items_center().overflow_hidden().child(word).into_any_element()
}

fn strip_toggle(parts: &FrameParts, (open, on_press): (bool, OnAction), sq_color: Hsla, arrow_dx: gpui_kit::Pixels, name: Option<AnyElement>, cx: &App) -> Key {
	let bar = cx.look().tokens.bar;
	let arrow_deg = if open { 0 } else { 180 };
	let status_tip = match &parts.doing {
		Doing::Idle => format!("{}, Activity", parts.teacher),
		Doing::Working(Some(step)) => format!("{}, {step}", parts.teacher),
		Doing::Working(None) => format!("{}, Working", parts.teacher),
		Doing::YourTurn => format!("{}, your turn", parts.teacher),
		Doing::NeedsYou => format!("{}, needs you", parts.teacher),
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
		.aria_expanded(open)
		.tip(status_tip);
	if let Some(name) = name {
		toggle = toggle.child(div().size(px(8.)).flex_none().bg(sq_color)).child(name);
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
	let needs_you = matches!(parts.doing, Doing::NeedsYou);
	let working = matches!(parts.doing, Doing::Working(_));
	let reduced = cx.reduce_motion();
	let badge_count = count_items(&parts.teacher_popover);
	let hovered = state.read(cx).hovered;
	state.update(cx, |s, cx| {
		s.sync_doing(needs_you, working, (open, reduced), cx);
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
	let (strip_w, bar, hover_mv) = {
		let look = cx.look();
		(look.tokens.size.strip_w, look.tokens.bar, look.moves.hover.enter)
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
	// The name shows only while the panel is closed.
	let name = (!open).then(|| sideways_name(parts.teacher.as_ref(), bar.ink, cx));
	let toggle = strip_toggle(parts, (open, on_press.clone()), sq_color, arrow_dx, name, cx);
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
