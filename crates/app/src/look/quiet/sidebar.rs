//! Quiet's sidebar, on the window's own tone: the row for the Mac's window buttons, the app row
//! with its menu and the magnifier, the places and the open spaces under one sliding fill for the
//! picked one, and the teacher's row pinned at the foot, which opens and closes Activity.

use gpui_kit::assets::IconName;
use gpui_kit::component::popover::Popover;
use gpui_kit::component::{Icon, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Hsla, Pixels, SharedString, TestSupportExt as _, Window, div, px};

use crate::frame::{Frame, act, go_to};
use crate::kit::keymap;
use crate::kit::keys::{self, Key, KeyKind};
use crate::kit::marks::{dot, square};
use crate::kit::not_built;
use crate::kit::words::{Role, Words};
use crate::kit::{ctl, reg_fills};
use crate::look::ActiveLook as _;
use crate::look::compose::FrameParts;
use crate::motion::fill;
use crate::pages::activity::Doing;
use crate::pages::{Place, SpacePage};
use crate::records::spaces::Space;

/// The sidebar's top row, where the Mac's window buttons sit.
const BUTTONS_ROW: f32 = 44.;
const TEACHER_ROW: f32 = 44.;
/// The app menu's rows: each one's words, the action of the app's one list it fires (which its key
/// fires too), and whether what it opens is built.
const MENU: [(&str, Option<&str>, bool); 5] = [("Settings", Some("open-settings"), true), ("Search lessons", Some("sessions-search"), false), ("Keyboard shortcuts", Some("shortcuts"), true), ("Release notes", None, false), ("Report a bug", None, false)];
/// The rows under the sliding fill before the spaces: Home, Ask and the room between.
const ROWS_BEFORE_SPACES: usize = 3;

/// A row of the sidebar, picked while it is the place you are.
fn nav_row(thing: &str, picked: bool, cx: &App) -> Key {
	let tokens = &cx.look().tokens;
	Key::new(ctl("nav", thing), KeyKind::Nav).slid(picked).h(tokens.size.nav_row).min_w_0().px(px(8.)).gap(px(8.))
}

/// The words of a sidebar row: text-1 while picked, text-2 at rest.
fn nav_words(text: impl Into<SharedString>, thing: &str, picked: bool, cx: &App) -> Words {
	let tokens = &cx.look().tokens;
	Words::new(text, Role::Ui, if picked { tokens.text.one } else { tokens.text.two }).named("nav", thing)
}

pub(super) fn sidebar(parts: &FrameParts, width: Pixels, window: &mut Window, cx: &mut App) -> AnyElement {
	let app_row = h_flex()
		.h(px(36.))
		.flex_none()
		.justify_between()
		.child(app_menu(cx))
		.child(keys::icon("nav", "search", IconName::Search, "Search", cx).tip(not_built::tip("Search lessons")));
	let rows = rows(parts, window, cx);
	let tokens = &cx.look().tokens;
	v_flex()
		.id(reg_fills("nav", "pins the teacher row at the foot"))
		.w(width)
		.h_full()
		.flex_none()
		.px(px(8.))
		.pb(px(8.))
		.bg(tokens.surface.side)
		.child(div().h(px(BUTTONS_ROW)).flex_none())
		.child(app_row)
		.child(div().h(px(12.)).flex_none())
		.child(rows)
		.child(div().flex_1())
		.child(teacher_row(parts, window, cx))
		.test_support()
		.into_any_element()
}

/// Home, Ask, the open spaces and "Add a space", with the picked one's fill sliding between them.
fn rows(parts: &FrameParts, window: &mut Window, cx: &mut App) -> AnyElement {
	let place_row = |thing: &str, words: &'static str, icon: IconName, place: Place, cx: &App| {
		let picked = parts.place == place;
		let color = if picked { cx.look().tokens.text.one } else { cx.look().tokens.text.two };
		nav_row(thing, picked, cx).child(Icon::new(icon).size(px(16.)).text_color(color)).child(nav_words(words, thing, picked, cx)).on_click(go_to(&parts.frame, place, window))
	};
	// While no space exists, the row points at the step Home asks for, a tone brighter.
	let tone = if parts.new_learner { cx.look().tokens.text.two } else { cx.look().tokens.text.three };
	let add = nav_row("add-space", false, cx)
		.child(Icon::new(IconName::Plus).size(px(16.)).text_color(tone))
		.child(Words::new("Add a space", Role::Ui, tone).named("nav", "add-space"))
		.tip(not_built::tip("Add a space"));
	let list = v_flex()
		.child(place_row("home", "Home", IconName::House, Place::Home, cx))
		.child(place_row("ask", "Ask", IconName::MessageCircle, Place::Ask, cx))
		.child(div().h(px(20.)).flex_none())
		.children(parts.spaces.iter().map(|space| space_row(parts, space, window, cx)))
		.child(add);
	let picked = match &parts.place {
		Place::Home => Some(0),
		Place::Ask => Some(1),
		Place::Space { id, .. } | Place::Plugin { space: id, .. } | Place::Mock { space: id, .. } => parts.spaces.iter().position(|space| &space.id == id).map(|at| ROWS_BEFORE_SPACES + at),
		_ => None,
	};
	let tone = cx.look().tokens.surface.nav_selected;
	fill::sliding("nav", list, picked, tone, window, cx)
}

fn space_row(parts: &FrameParts, space: &Space, window: &Window, cx: &App) -> AnyElement {
	let thing = format!("space-{}", space.id);
	let picked = matches!(&parts.place, Place::Space { id, .. } if *id == space.id);
	let progress = Place::Space { id: space.id.clone(), page: SpacePage::Progress };
	nav_row(&thing, picked, cx)
		.child(square(space.color_index, cx))
		.child(nav_words(space.name.clone(), &thing, picked, cx).cut())
		.on_click(go_to(&parts.frame, progress, window))
		.into_any_element()
}

/// The teacher's status dot: still and quiet while it does nothing, bright while it works, amber
/// while it needs the learner.
pub(super) fn doing_dot(doing: &Doing, cx: &App) -> Hsla {
	let tokens = &cx.look().tokens;
	match doing {
		Doing::Idle => tokens.text.three,
		Doing::Working(_) => tokens.text.one,
		Doing::NeedsYou => tokens.status.soon,
	}
}

/// The teacher's status dot and name, then what it is doing in a few words, and the panel icon:
/// one key that opens and closes Activity. While the teacher does nothing, no words follow its name.
fn teacher_row(parts: &FrameParts, window: &Window, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let doing = match &parts.doing {
		Doing::Idle | Doing::Working(None) => None,
		Doing::Working(Some(step)) => Some(Words::new(step.clone(), Role::Ui, tokens.text.three).named("nav", "teacher-doing").cut()),
		Doing::NeedsYou => Some(Words::new("needs you", Role::Ui, tokens.status.soon).named("nav", "teacher-doing").cut()),
	};
	Key::new(ctl("nav", "teacher"), KeyKind::Nav)
		.h(px(TEACHER_ROW))
		.min_w_0()
		.px(px(8.))
		.gap(px(8.))
		.child(dot(doing_dot(&parts.doing, cx)))
		.child(div().flex_none().child(Words::new(parts.teacher.clone(), Role::Ui, tokens.text.two).named("nav", "teacher")))
		.children(doing.map(|doing| div().flex_shrink(1.).min_w_0().child(doing)))
		.child(div().flex_1())
		.child(Icon::new(IconName::PanelRight).size(px(16.)).text_color(tokens.text.three))
		.on_click(act(&parts.frame, window, Frame::toggle_activity))
		.into_any_element()
}

/// "godspeed" with its chevron, which opens the app menu. A row with a key shows it at its end.
fn app_menu(cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let trigger = Key::new(ctl("nav", "app"), KeyKind::Nav)
		.h(tokens.size.bar_key)
		.px(px(8.))
		.gap(px(4.))
		.child(Words::new("godspeed", Role::Body, tokens.text.one).named("nav", "app"))
		.child(Icon::new(IconName::ChevronDown).size(px(14.)).text_color(tokens.text.three));
	Popover::new("app-menu")
		.trigger(trigger)
		.w(px(220.))
		.p(px(4.))
		.content(move |_, _, cx| {
			let popover = cx.entity();
			let rows = MENU.map(|(name, id, built)| {
				let popover = popover.clone();
				let thing = name.to_lowercase().replace(' ', "-");
				let tokens = &cx.look().tokens;
				let key = id.and_then(keys::hint).map(|key| Words::new(key, Role::Ui, tokens.text.three).named("menu", &format!("{thing}-key")));
				let row = Key::new(ctl("menu", &thing), KeyKind::Flat).h(tokens.size.nav_row).px(px(8.)).gap(px(16.)).child(div().flex_1().child(Words::new(name, Role::Ui, tokens.text.one).named("menu", &thing))).children(key);
				let row = if built { row } else { row.tip(not_built::tip(name)) };
				let fired = id.and_then(keymap::action).and_then(|action| action.fired());
				row.on_click(move |_, window, cx| {
					popover.update(cx, |menu, cx| menu.dismiss(window, cx));
					if let Some(action) = &fired {
						window.dispatch_action(action.boxed_clone(), cx);
					}
				})
			});
			v_flex().children(rows)
		})
		.into_any_element()
}
