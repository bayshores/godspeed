//! Quiet's frame: the sidebar on the window's own tone, and the content panel with its head,
//! inset from the window's other edges. At a narrow window the sidebar is hidden.

use gpui_kit::assets::IconName;
use gpui_kit::base::Selectable as _;
use gpui_kit::component::popover::Popover;
use gpui_kit::component::{Icon, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Entity, Pixels, SharedString, TestSupportExt as _, Window, div, px};

use crate::frame::{Frame, go_to};
use crate::kit::keys::{self, Key, KeyKind};
use crate::kit::marks::square;
use crate::kit::words::{Role, Words};
use crate::kit::{ctl, reg};
use crate::look::ActiveLook as _;
use crate::look::compose::{FrameParts, Head, Width};
use crate::pages::{Place, SpacePage};
use crate::records::spaces::Space;

/// The sidebar's top row, where the Mac's window buttons sit.
const BUTTONS_ROW: f32 = 44.;
/// The head's room on its left for the window buttons, when the sidebar is hidden and the head is
/// the window's top.
const BUTTONS_ROOM: f32 = 78.;
/// The app menu's rows, each leading to its own place.
const MENU: [&str; 5] = ["Settings", "Search lessons", "Keyboard shortcuts", "Release notes", "Report a bug"];

#[cfg(target_os = "macos")]
pub(in crate::look) fn traffic_lights() -> gpui_kit::Point<Pixels> {
	gpui_kit::point(px(16.), px(16.))
}

pub(in crate::look) fn frame(parts: FrameParts, window: &mut Window, cx: &mut App) -> AnyElement {
	let width = Width::of(window.viewport_size().width);
	let tokens = &cx.look().tokens;
	let nav = tokens.size.nav.at(width);
	let inset = tokens.space.inset.at(width);
	let sidebar = nav.map(|nav| sidebar(&parts, nav, window, cx));
	let head = head(&parts, width, nav.is_none(), window, cx);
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

/// A row of the sidebar, picked while it is the place you are.
fn nav_row(thing: &str, picked: bool, cx: &App) -> Key {
	let tokens = &cx.look().tokens;
	Key::new(ctl("nav", thing), KeyKind::Nav).selected(picked).h(tokens.size.nav_row).min_w_0().px(px(8.)).gap(px(8.))
}

/// The words of a sidebar row: text-1 while picked, text-2 at rest.
fn nav_words(text: impl Into<SharedString>, thing: &str, picked: bool, cx: &App) -> Words {
	let tokens = &cx.look().tokens;
	Words::new(text, Role::Ui, if picked { tokens.text.one } else { tokens.text.two }).named("nav", thing)
}

fn sidebar(parts: &FrameParts, width: Pixels, window: &Window, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let place_row = |thing: &str, words: &'static str, icon: IconName, place: Place| {
		let picked = parts.place == place;
		let colour = if picked { tokens.text.one } else { tokens.text.two };
		nav_row(thing, picked, cx).child(Icon::new(icon).size(px(16.)).text_color(colour)).child(nav_words(words, thing, picked, cx)).on_click(go_to(&parts.frame, place, window))
	};
	let add = nav_row("add-space", false, cx)
		.child(Icon::new(IconName::Plus).size(px(16.)).text_color(tokens.text.three))
		.child(Words::new("Add a space", Role::Ui, tokens.text.three).named("nav", "add-space"))
		.on_click(go_to(&parts.frame, Place::Outside("New space"), window));
	let app_row = h_flex()
		.h(px(36.))
		.flex_none()
		.justify_between()
		.child(app_menu(&parts.frame, cx))
		.child(keys::icon("nav", "search", IconName::Search, "Search", cx).on_click(go_to(&parts.frame, Place::Outside("Search"), window)));
	v_flex()
		.id(reg("nav"))
		.w(width)
		.h_full()
		.flex_none()
		.px(px(8.))
		.bg(tokens.surface.side)
		.child(div().h(px(BUTTONS_ROW)).flex_none())
		.child(app_row)
		.child(div().h(px(12.)).flex_none())
		.child(place_row("home", "Home", IconName::House, Place::Home))
		.child(place_row("ask", "Ask", IconName::MessageCircle, Place::Ask))
		.child(div().h(px(20.)).flex_none())
		.children(parts.spaces.iter().map(|space| space_row(parts, space, window, cx)))
		.child(add)
		.test_support()
		.into_any_element()
}

fn space_row(parts: &FrameParts, space: &Space, window: &Window, cx: &App) -> AnyElement {
	let thing = format!("space-{}", space.id);
	let picked = matches!(&parts.place, Place::Space { id, .. } if *id == space.id);
	let progress = Place::Space { id: space.id.clone(), page: SpacePage::Progress };
	nav_row(&thing, picked, cx)
		.child(square(space.colour, cx))
		.child(nav_words(space.name.clone(), &thing, picked, cx).cut())
		.on_click(go_to(&parts.frame, progress, window))
		.into_any_element()
}

/// "godspeed" with its chevron, which opens the app menu.
fn app_menu(frame: &Entity<Frame>, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let trigger = Key::new(ctl("nav", "app"), KeyKind::Nav)
		.h(tokens.size.bar_key)
		.px(px(8.))
		.gap(px(4.))
		.child(Words::new("godspeed", Role::Body, tokens.text.one).named("nav", "app"))
		.child(Icon::new(IconName::ChevronDown).size(px(14.)).text_color(tokens.text.three));
	let frame = frame.clone();
	Popover::new("app-menu")
		.trigger(trigger)
		.w(px(220.))
		.p(px(4.))
		.content(move |_, _, cx| {
			let popover = cx.entity();
			let rows = MENU.map(|name| {
				let (frame, popover) = (frame.clone(), popover.clone());
				let thing = name.to_lowercase().replace(' ', "-");
				let tokens = &cx.look().tokens;
				Key::new(ctl("menu", &thing), KeyKind::Flat).h(tokens.size.nav_row).px(px(8.)).child(Words::new(name, Role::Ui, tokens.text.one).named("menu", &thing)).on_click(move |_, window, cx| {
					popover.update(cx, |menu, cx| menu.dismiss(window, cx));
					frame.update(cx, |frame, cx| frame.go(Place::Outside(name), cx));
				})
			});
			v_flex().children(rows)
		})
		.into_any_element()
}

/// Where you are, along the panel's top.
fn head(parts: &FrameParts, width: Width, buttons: bool, window: &Window, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let content = match &parts.head {
		Head::Home { long, short } => Words::new(if width == Width::Narrow { short.clone() } else { long.clone() }, Role::Body, tokens.text.two).named("head", "where").into_any_element(),
		Head::Lesson { title } => Words::new(title.clone(), Role::Body, tokens.text.one).named("head", "where").cut().into_any_element(),
		Head::Named { title } => Words::new(title.clone(), Role::Body, tokens.text.one).named("head", "where").cut().into_any_element(),
		Head::Space { space, page } => space_head(&parts.frame, space, *page, window, cx),
	};
	h_flex()
		.id(reg("head"))
		.h(tokens.size.head)
		.flex_none()
		.min_w_0()
		.pl(if buttons { px(BUTTONS_ROOM) } else { px(16.) })
		.pr(px(8.))
		.child(content)
		.test_support()
		.into_any_element()
}

/// A space's square and name, its four tabs, and at the right the Edit space key.
fn space_head(frame: &Entity<Frame>, space: &Space, page: SpacePage, window: &Window, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let tabs = SpacePage::ALL.map(|tab| {
		let thing = format!("tab-{}", tab.name().to_lowercase());
		let picked = tab == page;
		let words = Words::new(tab.name(), Role::Ui, if picked { tokens.text.one } else { tokens.text.two }).named("head", &thing);
		let place = Place::Space { id: space.id.clone(), page: tab };
		Key::new(ctl("head", &thing), KeyKind::Flat).selected(picked).h(tokens.size.bar_key).px(tokens.space.key_side).child(words).on_click(go_to(frame, place, window))
	});
	let name = h_flex().min_w_0().gap(px(8.)).child(square(space.colour, cx)).child(Words::new(space.name.clone(), Role::Body, tokens.text.one).named("head", "where").cut());
	let edit = keys::icon("head", "edit-space", IconName::Pencil, "Edit space", cx).on_click(go_to(frame, Place::Outside("Edit space"), window));
	h_flex()
		.flex_1()
		.min_w_0()
		.gap(px(16.))
		.child(name)
		.child(h_flex().flex_none().gap(px(2.)).children(tabs))
		.child(div().flex_1())
		.child(edit)
		.into_any_element()
}
