//! Quiet's Home: the starter row under the box's column, then the Spaces band across the page.

use gpui_kit::assets::IconName;
use gpui_kit::component::{Icon, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, ClickEvent, ElementId, Pixels, TestSupportExt as _, Window, div, px};

use crate::kit::keys::flat_row;
use crate::kit::words::{Role, Words};
use crate::kit::ctl;
use crate::look::ActiveLook as _;
use crate::look::compose::{Room, Width};
use crate::pages::Place;
use crate::pages::home::{HomeModel, SpaceRow, Starter};

/// The box's column, which the starter rows share.
const COLUMN: f32 = 680.;
/// The band of Spaces is at most this wide, centred.
const BAND: f32 = 1280.;
/// The stack starts at least this far under the head.
const TOP: f32 = 48.;

pub(in crate::look) fn home(model: &HomeModel, room: Room, window: &mut Window, cx: &mut App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let side = tokens.space.page_side.at(room.width);
	let inner = room.size.width - side * 2.;
	let column = inner.min(px(COLUMN));
	let starter = model.starter.as_ref().map(|starter| starter_row(starter, model, column, window, cx));
	let per_row = match room.width {
		Width::Narrow => 1,
		Width::Medium => 2,
		Width::Wide | Width::VeryWide => 3,
	};
	let band = inner.min(px(BAND));
	let spaces = (!model.spaces.is_empty()).then(|| {
		let rows = model.spaces.chunks(per_row).map(|chunk| h_flex().gap(px(16.)).w(band).children(chunk.iter().map(|space| space_item(space, cx))));
		v_flex().gap(px(16.)).w(band).child(Words::new("Spaces", Role::Body, tokens.text.two).named("home", "spaces")).children(rows)
	});
	let id = ElementId::Name(format!("reg:scroll:home:{}", room.width.name()).into());
	v_flex()
		.id(id)
		.size_full()
		.overflow_y_scroll()
		.items_center()
		.px(side)
		.pt(px(TOP))
		.pb(px(TOP))
		.gap(px(40.))
		.children(starter.map(|row| div().w(column).child(row)))
		.children(spaces)
		.test_support()
		.into_any_element()
}

fn starter_row(starter: &Starter, model: &HomeModel, width: Pixels, window: &Window, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let detail = if starter.late { tokens.status.wrong } else { tokens.text.three };
	flat_row(ctl("home", "starter"), tokens.size.starter_row, None, cx)
		.w(width)
		.min_w_0()
		.px(px(12.))
		.gap(px(12.))
		.child(Icon::new(IconName::CalendarClock).size(px(16.)).flex_none().text_color(tokens.spaces[starter.colour].fill))
		.child(div().flex_1().min_w_0().flex().child(Words::new(starter.label.clone(), Role::Body, tokens.text.one).named("home", "starter").cut()))
		.child(Words::new(starter.detail.clone(), Role::Body, detail).named("home", "starter-when"))
		.on_click(window.listener_for(&model.frame, |frame, _: &ClickEvent, _, cx| frame.go(Place::Lesson, cx)))
		.test_support()
		.into_any_element()
}

fn space_item(space: &SpaceRow, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let thing = format!("space-{}", space.id);
	v_flex()
		.id(ctl("home", &thing))
		.flex_1()
		.flex_basis(px(0.))
		.min_w_0()
		.h(tokens.size.spaces_row)
		.justify_center()
		.px(px(12.))
		.rounded(tokens.radius.key)
		.child(
			h_flex()
				.min_w_0()
				.gap(px(8.))
				.child(div().size(px(8.)).flex_none().rounded(tokens.radius.square).bg(tokens.spaces[space.colour].fill))
				.child(Words::new(space.name.clone(), Role::Body, tokens.text.one).named("home", &thing).cut()),
		)
		.child(Words::new(space.line.clone(), Role::Ui, tokens.text.three).named("home", &format!("{thing}-line")).cut())
		.test_support()
		.into_any_element()
}
