//! Tool's frame: one workbench told apart by tone, with no line anywhere. The title row runs along
//! the top with the Spaces key, the search well centred on the window and two icon keys; the tree
//! of spaces sits at the left on the panel tone; the page, the deepest tone, has its head; Activity
//! docks at the right on the panel tone; and the status row runs along the foot. At a narrow window
//! the tree is hidden and the Spaces key slides it in over the page, which dims. At medium it folds
//! away while Activity is open, so the page keeps its room, and where the page would still keep too
//! little, Activity takes its place.

use gpui_kit::assets::IconName;
use gpui_kit::component::{Icon, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Entity, Pixels, TestSupportExt as _, Window, div, px};

use super::status::status_row;
use super::tree::tree;
use crate::frame::{Frame, act, go_to};
use crate::kit::keys::{self, Key, KeyKind};
use crate::kit::marks::square;
use crate::kit::words::{Role, Words};
use crate::kit::{activity, ctl, reg};
use crate::look::ActiveLook as _;
use crate::look::compose::{FrameParts, Head, Width};
use crate::motion::{self, Travel};
use crate::pages::activity::ActivityRoom;
use crate::pages::{Place, SpacePage};
use crate::records::spaces::Space;

/// The title row along the top, and its room at the left for the window buttons.
const TITLE_ROW: f32 = 36.;
const BUTTONS_ROOM: f32 = 76.;
/// The search well in the title row.
const SEARCH: f32 = 360.;
const SEARCH_HEIGHT: f32 = 28.;

#[cfg(target_os = "macos")]
pub(super) fn traffic_lights() -> gpui_kit::Point<Pixels> {
	gpui_kit::point(px(16.), px(12.))
}

pub(super) fn frame(parts: FrameParts, window: &mut Window, cx: &mut App) -> AnyElement {
	let viewport = window.viewport_size().width;
	let width = Width::of(viewport);
	let open = parts.activity.is_open();
	let (nav, full, beside, over, dim) = {
		let tokens = &cx.look().tokens;
		let nav = if open { tokens.size.nav_with_activity.at(width) } else { tokens.size.nav.at(width) };
		(nav, tokens.size.nav.at(width).unwrap_or(px(0.)), tokens.size.activity, tokens.size.nav_over, tokens.surface.dim)
	};
	let docked = nav.filter(|_| !parts.nav_shut);
	let room = ActivityRoom::of(viewport - docked.unwrap_or(px(0.)), beside, px(0.));
	let (moves, slide) = (cx.look().moves.activity, cx.look().moves.slide);
	// Read on every frame, so each value is at rest where it is and travels on its next change.
	let (tree_shown, shown, slid, dimmed) = window.with_element_namespace("frame", |window| {
		let share = |on: bool| if on { 1. } else { 0. };
		let tree_shown = motion::to("tree", share(docked.is_some()), moves.width, Travel::Place, window, cx);
		let shown = motion::to("activity", share(open), moves.width, Travel::Place, window, cx);
		(tree_shown, shown, motion::to("slide", share(parts.nav_out), slide, Travel::Place, window, cx), motion::to("dim", share(parts.nav_out), slide, Travel::Tone, window, cx))
	});
	let side = cx.look().tokens.surface.side;
	let tree_column = (tree_shown > 0.).then(|| clipped(tree(&parts, full, side, window, cx), full, tree_shown));
	let overlay = (nav.is_none() && (slid > 0. || dimmed > 0.)).then(|| {
		let shade = div().id("dim").absolute().inset_0().bg(dim.opacity(dimmed)).occlude().on_click(act(&parts.frame, window, |frame, cx| frame.slide_nav(false, cx))).test_support();
		let (overlay_tone, shadow) = (cx.look().tokens.surface.overlay, cx.look().tokens.shadow.raised.clone());
		let tree = div().absolute().top_0().bottom_0().left(-over * (1. - slid)).w(over).shadow(shadow).child(tree(&parts, over, overlay_tone, window, cx));
		[shade.into_any_element(), tree.into_any_element()]
	});
	let content = activity::content(&parts.frame, &parts.teacher, &parts.watched, room.hides(), window, cx);
	let head = head(&parts, width, window, cx);
	let title = title_row(&parts, width, nav.is_some(), window, cx);
	let status = status_row(&parts, width, window, cx);
	let page = div().id(reg("page")).flex_1().min_h_0().w_full().child(parts.page).test_support();
	let tokens = &cx.look().tokens;
	let column = v_flex().size_full().min_w_0().bg(tokens.surface.page).children(head).child(page).into_any_element();
	let (area, docked_activity) = match room {
		ActivityRoom::TakesPage => (activity::takes_page(column, content, open, parts.activity_changed, window, cx), None),
		ActivityRoom::Beside { .. } => {
			// The contents fade in from the look's start as it opens; closing, they go with its width.
			let contents = match parts.activity_changed {
				Some(changed) if open => moves.from + (1. - moves.from) * changed.at(moves.contents, moves.after, Travel::Tone, window, cx),
				_ => 1.,
			};
			let panel = div().id(reg("activity")).size_full().bg(side).child(div().size_full().opacity(contents).child(content)).test_support();
			let panel = (shown > 0.).then(|| clipped(panel.into_any_element(), beside, shown));
			(column, panel)
		}
	};
	let tokens = &cx.look().tokens;
	// Where Activity takes the page's place, it is on the panel tone too.
	let area = div().flex_1().min_w_0().h_full().bg(side).child(area);
	let middle = h_flex().relative().flex_1().min_h_0().w_full().children(tree_column).child(area).children(docked_activity).children(overlay.into_iter().flatten());
	v_flex().size_full().bg(tokens.surface.frame).child(title).child(middle).child(status).into_any_element()
}

/// `content`, `full` wide, in a column that has the `shown` share of its width and clips it, for a
/// panel that grows or folds away.
fn clipped(content: AnyElement, full: Pixels, shown: f32) -> AnyElement {
	div().flex_none().w(full * shown).h_full().overflow_hidden().child(div().w(full).h_full().child(content)).into_any_element()
}

/// The title row: the window buttons' room, the Spaces key, the search well centred on the window
/// (a key at narrow), and the keyboard and settings keys. `docks`: the tree has a docked place at
/// this width, so the Spaces key puts it away and back; else it slides it in over the page.
fn title_row(parts: &FrameParts, width: Width, docks: bool, window: &Window, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let hidden = if docks { parts.nav_shut } else { !parts.nav_out };
	let spaces = keys::icon("title", "spaces", IconName::PanelLeft, if hidden { "Show spaces" } else { "Hide spaces" }, cx).covered(!docks && parts.nav_out);
	let spaces = match (docks, parts.nav_out) {
		(true, _) => spaces.on_click(act(&parts.frame, window, Frame::toggle_nav)),
		(false, true) => spaces.on_click(act(&parts.frame, window, |frame, cx| frame.slide_nav(false, cx))),
		(false, false) => spaces.on_click(act(&parts.frame, window, |frame, cx| frame.slide_nav(true, cx))),
	};
	let search = Place::Outside("Search lessons");
	let well = if width == Width::Narrow {
		keys::icon("title", "search", IconName::Search, "Search lessons", cx).on_click(go_to(&parts.frame, search, window)).into_any_element()
	} else {
		let key = Key::new(ctl("title", "search"), KeyKind::Flat)
			.size_full()
			.px(px(8.))
			.gap(px(8.))
			.child(Icon::new(IconName::Search).size(px(14.)).text_color(tokens.text.three))
			.child(div().flex_1().min_w_0().child(Words::new("Search lessons", Role::Ui, tokens.text.three).named("title", "search")))
			.child(Words::new("⌘⇧F", Role::Ui, tokens.text.three).named("title", "search-key"))
			.on_click(go_to(&parts.frame, search, window));
		div().w(px(SEARCH)).h(px(SEARCH_HEIGHT)).rounded(tokens.radius.field).bg(tokens.surface.well).shadow(tokens.shadow.well.clone()).child(key).into_any_element()
	};
	let keyboard = keys::icon("title", "keyboard", IconName::Keyboard, "Keyboard shortcuts", cx).on_click(go_to(&parts.frame, Place::Outside("Keyboard shortcuts"), window));
	let settings = keys::icon("title", "settings", IconName::Settings, "Settings", cx).on_click(go_to(&parts.frame, Place::Outside("Settings"), window));
	let centred = div().absolute().inset_0().flex().items_center().justify_center().child(well);
	let ends = h_flex().size_full().pl(px(BUTTONS_ROOM)).pr(px(8.)).gap(px(4.)).child(spaces).child(div().flex_1()).child(keyboard).child(settings);
	div().id(reg("title")).relative().w_full().h(px(TITLE_ROW)).flex_none().bg(tokens.surface.frame).child(ends).child(centred).test_support().into_any_element()
}

/// The page head: where you are, and the page's own keys. Home draws its own head in its page.
fn head(parts: &FrameParts, width: Width, window: &Window, cx: &App) -> Option<AnyElement> {
	let tokens = &cx.look().tokens;
	let content = match &parts.head {
		Head::Home { .. } => return None,
		Head::Lesson { title } | Head::Named { title } => Words::new(title.clone(), Role::Strong, tokens.text.one).named("head", "where").cut().into_any_element(),
		Head::Space { space, page } => space_head(&parts.frame, space, *page, window, cx),
	};
	let side = tokens.space.page_side.at(width);
	Some(h_flex().id(reg("head")).h(tokens.size.head).flex_none().w_full().min_w_0().pl(side).pr(px(8.)).child(content).test_support().into_any_element())
}

/// A space's square and name, and after a chevron the page you are on; on Progress, "Edit space"
/// at the right.
fn space_head(frame: &Entity<Frame>, space: &Space, page: SpacePage, window: &Window, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let name = Words::new(space.name.clone(), Role::Strong, tokens.text.one).named("head", "where").cut();
	let trail = (page != SpacePage::Progress).then(|| {
		let chevron = Icon::new(IconName::ChevronRight).size(px(14.)).flex_none().text_color(tokens.text.three);
		h_flex().flex_none().gap(px(8.)).child(chevron).child(Words::new(page.name(), Role::Ui, tokens.text.two).named("head", "page"))
	});
	let edit = (page == SpacePage::Progress).then(|| {
		let words = Words::new("Edit space", Role::Ui, tokens.text.two).named("head", "edit-space");
		Key::new(ctl("head", "edit-space"), KeyKind::Flat).h(tokens.size.bar_key).px(px(8.)).child(words).on_click(go_to(frame, Place::Outside("Edit space"), window))
	});
	let square = square(space.colour, cx).size(px(10.));
	h_flex().flex_1().min_w_0().gap(px(8.)).child(square).child(div().min_w_0().flex().child(name)).children(trail).child(div().flex_1()).children(edit).into_any_element()
}
