//! Quiet's frame: the sidebar on the window's own tone, and the content panel with its head,
//! inset from the window's other edges. At a narrow window the sidebar is hidden.

use gpui_kit::assets::IconName;
use gpui_kit::component::{Icon, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, ClickEvent, Pixels, Point, TestSupportExt as _, Window, div, point, px};

use crate::kit::keys::flat_row;
use crate::kit::words::{Role, Words};
use crate::kit::{ctl, reg};
use crate::look::ActiveLook as _;
use crate::look::compose::{FrameParts, Head, Width};
use crate::pages::Place;
use crate::records::spaces::Space;

/// The sidebar's top row, where the Mac's window buttons sit.
const BUTTONS_ROW: f32 = 44.;
/// The head's room on its left for the window buttons, when the sidebar is hidden and the head is
/// the window's top.
const BUTTONS_ROOM: f32 = 78.;

pub(in crate::look) fn traffic_lights() -> Point<Pixels> {
	point(px(16.), px(16.))
}

pub(in crate::look) fn frame(parts: FrameParts, window: &mut Window, cx: &mut App) -> AnyElement {
	let width = Width::of(window.viewport_size().width);
	let tokens = &cx.look().tokens;
	let nav = tokens.size.nav.at(width);
	let inset = tokens.space.inset.at(width);
	let sidebar = nav.map(|nav| sidebar(&parts, nav, window, cx));
	let head = head(&parts.head, width, nav.is_none(), cx);
	let page = div().id(reg("page")).flex_1().min_h_0().child(parts.page).test_support();
	let panel = v_flex().id(reg("panel")).size_full().min_w_0().bg(tokens.surface.page).rounded(tokens.radius.panel).overflow_hidden().child(head).child(page).test_support();
	let left = if nav.is_some() { px(0.) } else { inset };
	h_flex()
		.size_full()
		.bg(tokens.surface.frame)
		.children(sidebar)
		.child(div().flex_1().min_w_0().h_full().pt(inset).pr(inset).pb(inset).pl(left).child(panel))
		.into_any_element()
}

fn sidebar(parts: &FrameParts, width: Pixels, window: &Window, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let at_home = parts.place == Place::Home;
	let words = if at_home { tokens.text.one } else { tokens.text.two };
	let home = flat_row(ctl("nav", "home"), tokens.size.nav_row, at_home.then_some(tokens.surface.nav_selected), cx)
		.px(px(8.))
		.gap(px(8.))
		.child(Icon::new(IconName::House).size(px(16.)).text_color(words))
		.child(Words::new("Home", Role::Ui, words).named("nav", "home"))
		.on_click(window.listener_for(&parts.frame, |frame, _: &ClickEvent, _, cx| frame.go(Place::Home, cx)))
		.test_support();
	v_flex()
		.id(reg("nav"))
		.w(width)
		.h_full()
		.flex_none()
		.px(px(8.))
		.bg(tokens.surface.side)
		.child(div().h(px(BUTTONS_ROW)).flex_none())
		.child(h_flex().h(px(36.)).flex_none().px(px(8.)).child(Words::new("godspeed", Role::Body, tokens.text.one).named("nav", "app")))
		.child(div().h(px(12.)).flex_none())
		.child(home)
		.child(div().h(px(20.)).flex_none())
		.children(parts.spaces.iter().map(|space| space_row(space, cx)))
		.test_support()
		.into_any_element()
}

fn space_row(space: &Space, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let thing = format!("space-{}", space.id);
	h_flex()
		.id(ctl("nav", &thing))
		.h(tokens.size.nav_row)
		.flex_none()
		.min_w_0()
		.px(px(8.))
		.gap(px(8.))
		.child(div().size(px(8.)).flex_none().rounded(tokens.radius.square).bg(tokens.spaces[space.colour].fill))
		.child(Words::new(space.name.clone(), Role::Ui, tokens.text.two).named("nav", &thing).cut())
		.test_support()
		.into_any_element()
}

/// Where you are, along the panel's top.
fn head(head: &Head, width: Width, buttons: bool, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let words = match head {
		Head::Home { long, short } => Words::new(if width == Width::Narrow { short.clone() } else { long.clone() }, Role::Body, tokens.text.two),
		Head::Lesson { title } => Words::new(title.clone(), Role::Body, tokens.text.one).cut(),
	};
	h_flex()
		.id(reg("head"))
		.h(tokens.size.head)
		.flex_none()
		.min_w_0()
		.pl(if buttons { px(BUTTONS_ROOM) } else { px(16.) })
		.pr(px(16.))
		.child(words.named("head", "where"))
		.test_support()
		.into_any_element()
}
