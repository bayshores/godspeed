//! Tool's tree, which shows every place at once as Zed's project panel shows a project: Home and
//! Ask, then a row for each open space with its chevron, colour square, name and, while its nearest
//! deadline is within the week, that time in the short form; under an open space its four pages;
//! "Lessons with no space" while some lesson has none; and "Add a space" pinned at the foot. One
//! fill slides to the picked row. The space you are in opens by itself, and a chevron opens or
//! folds a space's pages, whose rows glide in and out.

use gpui_kit::assets::IconName;
use gpui_kit::component::{Icon, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, ClickEvent, Hsla, Pixels, SharedString, TestSupportExt as _, Window, div, px, radians};

use crate::frame::go_to;
use crate::kit::keys::{self, Key, KeyKind};
use crate::kit::marks::square;
use crate::kit::words::{Role, Words};
use crate::kit::{ctl, reg};
use crate::look::ActiveLook as _;
use crate::look::compose::FrameParts;
use crate::look::moves::{Curve, Move};
use crate::motion::{self, Travel, fill};
use crate::pages::{Place, SpacePage};
use crate::records::spaces::Space;

/// The room between the places and the spaces.
const SPACES_GAP: f32 = 12.;
/// How far a space's pages sit in from its row.
const PAGES_IN: f32 = 28.;
/// A space's pages open and fold quicker than a page's glides, as a short list should.
const OPENS: Move = Move::ms(150, Curve::Quint);

/// The tree, `width` wide on `tone`.
pub(super) fn tree(parts: &FrameParts, width: Pixels, tone: Hsla, window: &mut Window, cx: &mut App) -> AnyElement {
	let mut rows = vec![place_row(parts, ("home", "Home"), IconName::House, Place::Home, window, cx), place_row(parts, ("ask", "Ask"), IconName::MessageCircle, Place::Ask, window, cx)];
	let mut picked = match parts.place {
		Place::Home => Some(0),
		Place::Ask => Some(1),
		_ => None,
	};
	rows.push(div().h(px(SPACES_GAP)).flex_none().into_any_element());
	for space in &parts.spaces {
		let open = motion::to(format!("tree-open:{}", space.id), if parts.expanded.contains(&space.id) { 1. } else { 0. }, OPENS, Travel::Place, window, cx);
		let here = match &parts.place {
			Place::Space { id, page } if *id == space.id => Some(*page),
			_ => None,
		};
		if here.is_some() && open < 1. {
			picked = Some(rows.len());
		}
		rows.push(space_row(parts, space, open, here.is_some(), window, cx));
		if open > 0. {
			for page in SpacePage::ALL {
				if here == Some(page) && open >= 1. {
					picked = Some(rows.len());
				}
				rows.push(page_row(parts, space, page, here == Some(page), open, window, cx));
			}
		}
	}
	if parts.no_space_lessons {
		let place = Place::Outside("Lessons with no space");
		if parts.place == place {
			picked = Some(rows.len());
		}
		rows.push(place_row(parts, ("no-space", "Lessons with no space"), IconName::Inbox, place, window, cx));
	}
	let list = v_flex().w_full().children(rows);
	let nav_selected = cx.look().tokens.surface.nav_selected;
	let rows = fill::sliding("tree", list, picked, nav_selected, window, cx);
	v_flex().id(reg("nav")).w(width).h_full().flex_none().pt(px(8.)).bg(tone).child(rows).child(div().flex_1()).child(add_space(parts, window, cx)).test_support().into_any_element()
}

/// A row of the tree, its fill drawn by the sliding fill.
fn row(thing: &str, picked: bool, cx: &App) -> Key {
	let tokens = &cx.look().tokens;
	Key::new(ctl("nav", thing), KeyKind::Nav).slid(picked).w_full().min_w_0().h(tokens.size.nav_row).px(px(8.)).gap(px(8.))
}

/// Home, Ask or another place, with its icon and its words.
fn place_row(parts: &FrameParts, (thing, words): (&str, &'static str), icon: IconName, place: Place, window: &Window, cx: &App) -> AnyElement {
	let picked = parts.place == place;
	let tokens = &cx.look().tokens;
	let tone = if picked { tokens.text.one } else { tokens.text.two };
	let icon = Icon::new(icon).size(px(16.)).flex_none().text_color(tone);
	row(thing, picked, cx).child(icon).child(Words::new(words, Role::Ui, tone).named("nav", thing).cut()).on_click(go_to(&parts.frame, place, window)).into_any_element()
}

/// A space's row: its chevron, which opens or folds its pages, its square and name, which open its
/// Progress, and its nearest deadline's time while that is within the week. `open` is how far its
/// pages are open, which turns the chevron.
fn space_row(parts: &FrameParts, space: &Space, open: f32, here: bool, window: &Window, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let thing = format!("space-{}", space.id);
	let chevron = Icon::new(IconName::ChevronRight).size(px(12.)).text_color(tokens.text.three).rotate(radians(open * std::f32::consts::FRAC_PI_2));
	let id = space.id.clone();
	let toggle = window.listener_for(&parts.frame, move |frame, _: &ClickEvent, _, cx| frame.toggle_space(id.clone(), cx));
	let chevron = Key::new(ctl("nav", &format!("chevron-{}", space.id)), KeyKind::Flat).size(px(20.)).justify_center().child(chevron).on_click(toggle);
	let (role, tone) = if here { (Role::Strong, tokens.text.one) } else { (Role::Ui, tokens.text.two) };
	let near = parts.nearest.iter().find(|near| near.space_id == space.id && near.this_week);
	let when = near.map(|near| Words::new(near.short.clone(), Role::Count, if near.late { tokens.status.wrong } else { tokens.text.three }).named("nav", &format!("{thing}-when")));
	let progress = Place::Space { id: space.id.clone(), page: SpacePage::Progress };
	row(&thing, false, cx)
		.pl(px(2.))
		.child(keys::own_press(chevron))
		.child(square(space.colour, cx).size(px(10.)))
		.child(div().flex_1().min_w_0().flex().child(Words::new(space.name.clone(), role, tone).named("nav", &thing).cut()))
		.children(when)
		.on_click(go_to(&parts.frame, progress, window))
		.into_any_element()
}

/// One of a space's pages, in from its row; its height and its words are the `open` share of a
/// row's while it opens or folds.
fn page_row(parts: &FrameParts, space: &Space, page: SpacePage, picked: bool, open: f32, window: &Window, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let name = SharedString::from(page.name().to_lowercase());
	let thing = format!("{}-{name}", space.id);
	let icon = match page {
		SpacePage::Progress => IconName::LayoutGrid,
		SpacePage::Files => IconName::Folder,
		SpacePage::Deadlines => IconName::Calendar,
		SpacePage::Graph => IconName::Share2,
	};
	let tone = if picked { tokens.text.one } else { tokens.text.two };
	let place = Place::Space { id: space.id.clone(), page };
	let key = row(&thing, picked, cx).pl(px(PAGES_IN)).child(Icon::new(icon).size(px(16.)).flex_none().text_color(tone)).child(Words::new(page.name(), Role::Ui, tone).named("nav", &thing).cut()).on_click(go_to(&parts.frame, place, window));
	div().w_full().h(tokens.size.nav_row * open).overflow_hidden().opacity(open).child(key).into_any_element()
}

/// "Add a space", pinned at the foot. While no space exists it points at the step Home asks for, a
/// tone brighter.
fn add_space(parts: &FrameParts, window: &Window, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let tone = if parts.new_learner { tokens.text.two } else { tokens.text.three };
	let key = row("add-space", false, cx).child(Icon::new(IconName::Plus).size(px(16.)).flex_none().text_color(tone)).child(Words::new("Add a space", Role::Ui, tone).named("nav", "add-space"));
	div().w_full().pb(px(8.)).child(key.on_click(go_to(&parts.frame, Place::Outside("New space"), window))).into_any_element()
}
