//! Quiet's sidebar, on the window's own tone: the row for the Mac's window buttons, the app row
//! with its menu and the magnifier, the places and the open spaces under one sliding fill for the
//! picked one, and the teacher's row pinned at the foot, which opens and closes Activity.

use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::base::Selectable as _;
use gpui_kit::component::{Icon, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{Anchor, AnyElement, App, Entity, Hsla, MouseButton, Pixels, SharedString, TestSupportExt as _, Window, div, px};

use crate::frame::{Frame, act, go_to};
use crate::kit::keymap;
use crate::kit::keys::{self, Key, KeyKind};
use crate::kit::marks::{dot, square};
use crate::kit::menu::{self, MenuItem, MenuLead};
use crate::kit::not_built;
use crate::kit::popup;
use crate::kit::teacher_popover::teacher_popover;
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
/// The app menu's rows: words, icon, action id from the one shortcut list, and whether built.
const MENU: [(&str, IconName, Option<&str>, bool); 5] = [
	("Settings", IconName::Settings, Some("open-settings"), true),
	("Search lessons", IconName::Search, Some("sessions-search"), true),
	("Keyboard shortcuts", IconName::Keyboard, Some("shortcuts"), true),
	("Release notes", IconName::FileText, None, true),
	("Report a bug", IconName::Bug, None, true),
];
/// The rows under the sliding fill before the spaces: Home, Study, Ask and the room between.
const ROWS_BEFORE_SPACES: usize = 4;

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
	let frame = parts.frame.clone();
	let noise = parts.sounds_on.then(|| {
		keys::icon("nav", "noise", IconName::AudioLines, "Noise", cx)
			.selected(parts.noise_playing)
			.on_click(act(&parts.frame, window, Frame::toggle_noise))
	});
	let search = keys::icon("nav", "search", IconName::Search, "Search lessons", cx).on_click(move |_, window, cx| frame.update(cx, |frame, cx| frame.show_search(window, cx)));
	let actions = h_flex().gap(px(2.)).children(noise).child(search);
	let app_row = h_flex().h(px(36.)).flex_none().justify_between().child(app_menu(&parts.frame, window, cx)).child(actions);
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

fn is_picked_space(place: &Place, id: &SharedString) -> bool {
	matches!(place, Place::Space { id: at, .. } | Place::Plugin { space: at, .. } | Place::Mock { space: at, .. } if at == id)
}

/// Home, Study, Ask, the open spaces and "Add a space", with the picked one's fill sliding between them.
fn rows(parts: &FrameParts, window: &mut Window, cx: &mut App) -> AnyElement {
	let home = place_row(parts, "home", "Home", IconName::House, Place::Home, window, cx);
	let study = place_row(parts, "study", "Study", IconName::Pencil, Place::Study, window, cx);
	let ask = place_row(parts, "ask", "Ask", IconName::MessageCircle, Place::Ask(None), window, cx);
	// While no space exists, the row points at the step Home asks for, a tone brighter.
	let tone = if parts.new_learner { cx.look().tokens.text.two } else { cx.look().tokens.text.three };
	let add = add_space_row(parts, tone, window, cx);
	let spaces: Vec<AnyElement> = parts.spaces.iter().map(|space| space_row(parts, space, window, cx)).collect();
	let list = v_flex().child(home).child(study).child(ask).child(div().h(px(20.)).flex_none()).children(spaces).child(add);
	let picked = match &parts.place {
		Place::Home => Some(0),
		Place::Study => Some(1),
		Place::Ask(_) => Some(2),
		place => parts.spaces.iter().position(|space| is_picked_space(place, &space.id)).map(|at| ROWS_BEFORE_SPACES + at),
	};
	let tone = cx.look().tokens.surface.nav_selected;
	fill::sliding("nav", list, picked, tone, window, cx)
}

fn place_row(parts: &FrameParts, thing: &str, words: &'static str, icon: IconName, place: Place, window: &Window, cx: &App) -> Key {
	let picked = parts.place == place || (matches!(place, Place::Ask(_)) && matches!(parts.place, Place::Ask(_)));
	let color = if picked { cx.look().tokens.text.one } else { cx.look().tokens.text.two };
	nav_row(thing, picked, cx).child(Icon::new(icon).size(px(16.)).text_color(color)).child(nav_words(words, thing, picked, cx)).on_click(go_to(&parts.frame, place, window))
}

/// "+ Add a space" row: opens the Add a space dialog directly when no closed space and no unspaced
/// lesson exists; otherwise opens a menu with "New space", closed spaces to reopen, and "Lessons
/// with no space".
fn add_space_row(parts: &FrameParts, tone: Hsla, window: &mut Window, cx: &mut App) -> AnyElement {
	let trigger = nav_row("add-space", false, cx)
		.w_full()
		.child(Icon::new(IconName::Plus).size(px(16.)).text_color(tone))
		.child(Words::new("Add a space", Role::Ui, tone).named("nav", "add-space"));
	if parts.closed_spaces.is_empty() && !parts.has_no_space_lessons {
		let frame = parts.frame.clone();
		return trigger.on_click(move |_, window, cx| frame.update(cx, |frame, cx| frame.open_add_space(window, cx))).into_any_element();
	}
	let new_frame = parts.frame.clone();
	let mut items = vec![MenuItem {
		id: "new-space".into(),
		lead: MenuLead::Icon(IconName::Plus),
		label: "New space".into(),
		hint: None,
		tip: None,
		danger: false,
		on_pick: Rc::new(move |window, cx| new_frame.update(cx, |frame, cx| frame.open_add_space(window, cx))),
	}];
	for closed in &parts.closed_spaces {
		let frame = parts.frame.clone();
		let id = closed.id.clone();
		items.push(MenuItem {
			id: format!("reopen-{}", closed.id).into(),
			lead: MenuLead::Square(closed.color_index),
			label: closed.name.clone(),
			hint: Some("Reopen".into()),
			tip: None,
			danger: false,
			on_pick: Rc::new(move |_, cx| frame.update(cx, |frame, cx| frame.reopen_and_open_space(id.clone(), cx))),
		});
	}
	if parts.has_no_space_lessons {
		let frame = parts.frame.clone();
		items.push(MenuItem {
			id: "no-space-lessons".into(),
			lead: MenuLead::Icon(IconName::BookOpen),
			label: "Lessons with no space".into(),
			hint: None,
			tip: None,
			danger: false,
			on_pick: Rc::new(move |_, cx| frame.update(cx, |frame, cx| frame.go(Place::NoSpace(SpacePage::Progress), cx))),
		});
	}
	menu::menu("add-space-menu", trigger, Anchor::BottomLeft, items, window, cx)
}

fn space_row(parts: &FrameParts, space: &Space, window: &mut Window, cx: &mut App) -> AnyElement {
	let thing = format!("space-{}", space.id);
	let menu_id = format!("space-more:{}", space.id);
	let picked = is_picked_space(&parts.place, &space.id);
	let progress = Place::Space { id: space.id.clone(), page: SpacePage::Progress };
	let open = popup::is_shown(&menu_id, cx);
	let more = space_more_menu(&parts.frame, space, &menu_id, window, cx);
	let right_id = menu_id.clone();
	let row = nav_row(&thing, picked, cx)
		.w_full()
		.child(square(space.color_index, cx))
		.child(div().flex_1().min_w_0().flex().child(nav_words(space.name.clone(), &thing, picked, cx).cut()))
		.end(div(), more)
		.keep_end(open)
		.on_click(go_to(&parts.frame, progress, window));
	div()
		.w_full()
		.on_mouse_down(MouseButton::Right, move |_, window, cx| {
			cx.stop_propagation();
			let _ = popup::open(&right_id, window, cx);
		})
		.child(row)
		.into_any_element()
}

/// The three-dot More key and menu for a space row: Close space and Delete space.
fn space_more_menu(frame: &Entity<Frame>, space: &Space, menu_id: &str, window: &mut Window, cx: &mut App) -> AnyElement {
	let trigger = keys::icon("nav", &format!("more-{}", space.id), IconName::Ellipsis, "More", cx).size(px(24.));
	let (close_frame, close_id, close_name, close_color) = (frame.clone(), space.id.clone(), space.name.clone(), space.color_index);
	let (del_frame, del_id, del_name) = (frame.clone(), space.id.clone(), space.name.clone());
	let items = vec![
		MenuItem {
			id: "close-space".into(),
			lead: MenuLead::Icon(IconName::Archive),
			label: "Close space".into(),
			hint: None,
			tip: None,
			danger: false,
			on_pick: Rc::new(move |window, cx| close_frame.update(cx, |frame, cx| frame.ask_close_space(close_id.clone(), close_name.clone(), close_color, window, cx))),
		},
		MenuItem {
			id: "delete-space".into(),
			lead: MenuLead::Icon(IconName::Trash),
			label: "Delete space".into(),
			hint: None,
			tip: None,
			danger: true,
			on_pick: Rc::new(move |window, cx| del_frame.update(cx, |frame, cx| frame.ask_delete_space(del_id.clone(), del_name.clone(), window, cx))),
		},
	];
	div().flex_none().on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation()).child(menu::menu(SharedString::from(menu_id.to_owned()), trigger, Anchor::TopRight, items, window, cx)).into_any_element()
}

/// The teacher's status dot: still and quiet while it does nothing, bright while it works, amber
/// while it needs the learner.
pub(super) fn doing_dot(doing: &Doing, cx: &App) -> Hsla {
	let tokens = &cx.look().tokens;
	match doing {
		Doing::Idle => tokens.text.three,
		Doing::Working(_) | Doing::YourTurn => tokens.text.one,
		Doing::NeedsYou => tokens.status.soon,
	}
}

/// The teacher's status dot and name, then what it is doing in a few words, and the panel icon:
/// one key that opens and closes Activity, paired with the compact upward popover trigger whenever
/// live updates wait (`needs you`, `your turn`, `Go to`, or a last-day deadline).
fn teacher_row(parts: &FrameParts, window: &mut Window, cx: &mut App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let doing = match &parts.doing {
		Doing::Idle | Doing::Working(None) => None,
		Doing::Working(Some(step)) => Some(Words::new(step.clone(), Role::Ui, tokens.text.three).named("nav", "teacher-doing").cut()),
		Doing::YourTurn => Some(Words::new("your turn", Role::Ui, tokens.text.one).named("nav", "teacher-doing").cut()),
		Doing::NeedsYou => Some(Words::new("needs you", Role::Ui, tokens.status.soon).named("nav", "teacher-doing").cut()),
	};
	let btn = Key::new(ctl("nav", "teacher"), KeyKind::Nav)
		.h(px(TEACHER_ROW))
		.min_w_0()
		.px(px(8.))
		.gap(px(8.))
		.child(dot(doing_dot(&parts.doing, cx)))
		.child(div().flex_none().child(Words::new(parts.teacher.clone(), Role::Ui, tokens.text.two).named("nav", "teacher")))
		.children(doing.map(|doing| div().flex_shrink(1.).min_w_0().child(doing)))
		.child(div().flex_1())
		.child(Icon::new(IconName::PanelRight).size(px(16.)).text_color(tokens.text.three))
		.on_click(act(&parts.frame, window, Frame::toggle_activity));
	if parts.teacher_popover.has_items() {
		h_flex()
			.w_full()
			.min_w_0()
			.items_center()
			.gap(px(2.))
			.child(btn.flex_1())
			.child(teacher_popover(&parts.frame, &parts.teacher_popover, window, cx))
			.into_any_element()
	} else {
		btn.into_any_element()
	}
}

/// "godspeed" with its chevron, which opens the app menu. Each row carries its icon, words, and
/// shortcut hint from the app's one list.
fn app_menu(frame: &Entity<Frame>, window: &mut Window, cx: &mut App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let trigger = Key::new(ctl("nav", "app"), KeyKind::Nav)
		.h(tokens.size.bar_key)
		.px(px(8.))
		.gap(px(4.))
		.child(Words::new("godspeed", Role::Body, tokens.text.one).named("nav", "app"))
		.child(Icon::new(IconName::ChevronDown).size(px(14.)).text_color(tokens.text.three));
	let items = MENU
		.into_iter()
		.map(|(name, icon, id, built)| {
			let thing = name.to_lowercase().replace(' ', "-");
			let fired = id.and_then(keymap::action).and_then(|action| action.fired());
			let frame = frame.clone();
			MenuItem {
				id: thing.into(),
				lead: MenuLead::Icon(icon),
				label: name.into(),
				hint: id.and_then(keys::hint),
				tip: (!built).then(|| not_built::tip(name)),
				danger: false,
				on_pick: Rc::new(move |window, cx| {
					if let Some(action) = &fired {
						window.dispatch_action(action.boxed_clone(), cx);
					} else if name == "Release notes" {
						frame.update(cx, |frame, cx| frame.show_whats_new(None, window, cx));
					} else if name == "Report a bug" {
						cx.open_url("https://github.com/bayshores/godspeed/issues/new");
					}
				}),
			}
		})
		.collect();
	menu::menu("app-menu", trigger, Anchor::TopLeft, items, window, cx)
}
