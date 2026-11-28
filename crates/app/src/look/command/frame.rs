//! Command's frame: three bands, and nothing else is chrome. The frame bar runs along the top, the
//! foot bar along the bottom, and between them the page: its head on the floor and its panels in an
//! 8 point gutter. Activity docks at the right as a panel of its own from under the frame bar to
//! above the foot bar, pushing the page aside as it grows, and takes the page's area where the page
//! would keep too little beside it. The palette opens from the command bar over everything under the
//! frame bar.

use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Pixels, TestSupportExt as _, Window, div};

use super::bar::frame_bar;
use super::foot::foot_bar;
use super::head::head;
use super::palette::{overlay, palette};
use super::tokens::panel_shadow;
use crate::kit::{activity, reg};
use crate::look::ActiveLook as _;
use crate::look::compose::{FrameParts, Width};
use crate::motion::{self, Travel};
use crate::pages::activity::ActivityRoom;

#[cfg(target_os = "macos")]
pub(super) fn traffic_lights() -> gpui_kit::Point<Pixels> {
	gpui_kit::point(gpui_kit::px(20.), gpui_kit::px(20.))
}

pub(super) fn frame(parts: FrameParts, window: &mut Window, cx: &mut App) -> AnyElement {
	let viewport = window.viewport_size().width;
	let narrow = Width::of(viewport) == Width::Narrow;
	let open = parts.activity.is_open();
	let (inset, beside) = (cx.look().tokens.space.inset.at(Width::of(viewport)), cx.look().tokens.size.activity);
	let room = ActivityRoom::of(viewport - inset * 2., beside, inset);
	let moves = cx.look().moves.activity;
	let shown = window.with_element_namespace("frame", |window| motion::to("activity", if open { 1. } else { 0. }, moves.width, Travel::Place, window, cx));
	let palette = palette(&parts, window, cx);
	let (bar, field) = frame_bar(&parts, &palette, narrow, window, cx);
	let foot = foot_bar(&parts, narrow, window, cx);
	let over = overlay(&parts, &palette, field, window, cx);
	let content = activity::content(&parts.frame, &parts.teacher, &parts.watched, room.hides(), window, cx);
	let head = head(&parts, narrow, window, cx);
	let page = div().id(reg("page")).flex_1().min_h_0().w_full().child(parts.page).test_support();
	let column = v_flex().size_full().min_w_0().child(head).child(page).into_any_element();
	let tokens = &cx.look().tokens;
	let (area, docked) = match room {
		ActivityRoom::TakesPage => {
			let panel = div().size_full().pb(inset).child(div().size_full().bg(tokens.surface.side).rounded(tokens.radius.panel).overflow_hidden().child(content));
			(activity::takes_page(column, panel.into_any_element(), open, parts.activity_changed, window, cx), None)
		}
		ActivityRoom::Beside { .. } => {
			// The contents fade in as it opens; closing, they go with its width.
			let contents = match parts.activity_changed {
				Some(changed) if open => moves.from + (1. - moves.from) * changed.at(moves.contents, moves.after, Travel::Tone, window, cx),
				_ => 1.,
			};
			(column, (shown > 0.).then(|| docked_activity(content, shown, (inset, contents), cx)))
		}
	};
	let tokens = &cx.look().tokens;
	let middle = h_flex().flex_1().min_h_0().w_full().child(div().flex_1().min_w_0().h_full().px(inset).child(area)).children(docked);
	v_flex().relative().size_full().bg(tokens.surface.frame).child(bar).child(middle).child(foot).children(over).into_any_element()
}

/// Activity docked at the right as a panel, with the `shown` share of its width and of the gutter
/// at its right, its contents at their full width and clipped while it opens or closes.
fn docked_activity(content: AnyElement, shown: f32, (inset, contents): (Pixels, f32), cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let full = tokens.size.activity;
	let panel = div().id(reg("activity")).size_full().bg(tokens.surface.side).rounded(tokens.radius.panel).shadow(panel_shadow()).overflow_hidden().child(div().w(full).h_full().opacity(contents).child(content)).test_support();
	div().flex_none().w(full * shown).mr(inset * shown).h_full().pb(inset).child(panel).into_any_element()
}
