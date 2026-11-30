//! `v0.6.83` Right-Edge Teacher Strip (`reg:strip`): `28 px` wide `#000000` bar down the right
//! edge under the top bar. Shows the teacher's status square, open/close arrow and active status
//! mark (clicking toggles the docked Activity panel), plus the bottom Peek pop-up trigger
//! (`kit::teacher_popover`) whenever live updates wait.

use gpui_kit::base::Selectable as _;
use gpui_kit::component::v_flex;
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Hsla, TestSupportExt as _, Window, div, px};

use crate::frame::{Frame, act};
use crate::kit::keys::{Key, KeyKind};
use crate::kit::pixel::{self, NOOK_SIZE, NookKind};
use crate::kit::pixel_icon::{PixelGlyph, PixelIcon};
use crate::kit::teacher_popover::teacher_popover;
use crate::kit::words::{Role, Words};
use crate::kit::{ctl, reg_fills};
use crate::look::ActiveLook as _;
use crate::look::compose::FrameParts;
use crate::pages::activity::Doing;

/// Teacher indicator square tone on the dark strip.
fn doing_square(doing: &Doing, cx: &App) -> Hsla {
	let bar = cx.look().tokens.bar;
	match doing {
		Doing::Idle => bar.muted,
		Doing::Working(_) | Doing::YourTurn => bar.ink,
		Doing::NeedsYou => bar.soon,
	}
}

/// Draws the 28 px Right-Edge Teacher Strip down the right edge under the top bar.
pub(super) fn strip(parts: &FrameParts, window: &mut Window, cx: &mut App) -> AnyElement {
	let (strip_w, bar) = {
		let tokens = &cx.look().tokens;
		(tokens.size.strip_w, tokens.bar)
	};
	let open = parts.activity.is_open();
	let sq_color = doing_square(&parts.doing, cx);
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

	let toggle = Key::new(ctl("nav", "teacher"), KeyKind::Bar)
		.w_full()
		.py(px(10.))
		.corner(px(0.))
		.flex_col()
		.justify_center()
		.gap(px(10.))
		.selected(open)
		.tip(status_tip)
		.child(div().size(px(8.)).flex_none().bg(sq_color))
		.child(PixelIcon::new(PixelGlyph::Chevron).rotate(arrow_deg).color(bar.ink))
		.children(flag.map(|(glyph, bg, fg)| {
			div()
				.w(px(20.))
				.py(px(4.))
				.flex()
				.justify_center()
				.bg(bg)
				.child(Words::new(glyph, Role::Small, fg).named("strip", "flag"))
		}))
		.on_click(act(&parts.frame, window, Frame::toggle_activity));

	let peek = parts.teacher_popover.has_items().then(|| teacher_popover(&parts.frame, &parts.teacher_popover, window, cx));

	v_flex()
		.id(reg_fills("strip", "pins the teacher toggle at top and peek trigger at foot"))
		.relative()
		.w(strip_w)
		.h_full()
		.flex_none()
		.px(px(2.))
		.py(px(4.))
		.items_center()
		.bg(bar.fill)
		.child(div().absolute().top_0().left(px(-NOOK_SIZE)).child(pixel::nook(NookKind::TopRight, bar.fill)))
		.child(toggle)
		.child(div().flex_1())
		.children(peek)
		.test_support()
		.into_any_element()
}
