//! `v0.6.83` Top Bar (`reg:top-bar`): full-width `#000000` bar (`48 px` tall at `>= 1100`, two
//! `48 px` lines at `< 1100`), replacing the old left sidebar.
//!
//! Left: Home, open Space tabs (each with an 8 px color square; the lit space tab is a solid block
//! of its space color with `#0c0c0c` dark ink and inline `›` crumb for deeper pages), `+`
//! (Add/Reopen/No-space), Study, and Ask.
//! Right: page actions (flat bar words), Quick File Tree (`Files`), zoom reset (`BarZoom`),
//! `Noise`, `DotGothic16` date & clock, and `Menu`. Empty space carries macOS window drag.

use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::base::Selectable;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{Anchor, AnyElement, App, Entity, Hsla, MouseButton, Pixels, SharedString, TestSupportExt as _, Window, WindowControlArea, div, px};

use super::lesson_head::{lesson_bar_actions, lesson_bar_crumb};
use super::mock::{mock_bar_clock, mock_bar_crumb};
use crate::frame::{Frame, act, go_to};
use crate::kit::cheat_sheet::head::{SheetHeadProps, cheat_sheet_bar_actions, cheat_sheet_bar_crumb};
use crate::kit::keymap;
use crate::kit::keys::{self, Key, KeyKind};
use crate::kit::marks::square;
use crate::kit::menu::{self, MenuItem, MenuLead};
use crate::kit::pixel_icon::{PixelGlyph, PixelIcon};
use crate::kit::popup;
use crate::kit::words::{Role, Words};
use crate::kit::{ctl, reg};
use crate::look::ActiveLook as _;
use crate::look::compose::{DeadlineHead, FrameParts, Head};
use crate::magnifier;
use crate::pages::{Place, SpacePage};
use crate::records::spaces::Space;

/// Left gutter reserved for macOS traffic lights inside the 48 px top bar.
#[cfg(target_os = "macos")]
const TRAFFIC_GUTTER: f32 = 78.;
#[cfg(not(target_os = "macos"))]
const TRAFFIC_GUTTER: f32 = 8.;

/// Inner height of a flat bar word inside a 48 px row, leaving 2 px top & bottom so keyboard
/// focus rings stay strictly inside the window.
pub(super) const WORD_H: f32 = 44.;
/// Height of a bottom-flush nav index tab inside a 48 px bar row (`y = 2..48`, keeping the 2 px
/// top focus ring inside the window while meeting the page canvas cleanly).
const TAB_H: f32 = 46.;

/// App menu entries: label, icon, optional shortcut action id.
/// Keep Settings at 0 and Search lessons at 1 (arrow-down order).
const APP_MENU: [(&str, IconName, Option<&str>); 6] = [
	("Settings", IconName::Settings, Some("open-settings")),
	("Search lessons", IconName::Search, Some("sessions-search")),
	("Keyboard shortcuts", IconName::Keyboard, Some("shortcuts")),
	("Release notes", IconName::FileText, None),
	("Report a bug", IconName::Bug, None),
	("Open godspeed Folder", IconName::FolderOpen, None),
];

/// A flat word as tall as the top bar (`barWord`): `on` renders as a solid block of bar ink with
/// bar-dark text; off renders bar ink with subtle hover.
pub(super) fn bar_word(page: &str, thing: &str, label: impl Into<SharedString>, on: bool, cx: &App) -> Key {
	let bar = cx.look().tokens.bar;
	let fg = if on { bar.fill } else { bar.ink };
	let mut key = Key::new(ctl(page, thing), KeyKind::Bar)
		.h(px(WORD_H))
		.px(px(10.))
		.corner(px(0.))
		.selected(on)
		.child(Words::new(label, Role::Ui, fg).named(page, thing));
	if on {
		key = key.fill(bar.ink);
	}
	key
}

/// Formats `now_ms` into `(MM/DD/YYYY, HH:MM)` for the DotGothic16 date and clock.
fn bar_datetime(now_ms: i64) -> (SharedString, SharedString) {
	let dt = gs_base::time::local(now_ms);
	let date = format!("{:02}/{:02}/{:04}", dt.month(), dt.day(), dt.year());
	let clock = format!("{:02}:{:02}", dt.hour(), dt.minute());
	(date.into(), clock.into())
}

/// Which open space id (if any) owns the active route.
fn active_space_id(parts: &FrameParts) -> Option<&str> {
	match &parts.place {
		Place::Space { id, .. } | Place::Plugin { space: id, .. } | Place::Mock { space: id, .. } => Some(id.as_ref()),
		_ => match &parts.head {
			Head::Lesson { space: Some(s), .. } | Head::Mock { space: Some(s), .. } => Some(s.id.as_ref()),
			Head::Deadline(info) => info.space.as_ref().map(|s| s.id.as_ref()),
			Head::CheatSheet { space: Some(s), .. } => Some(s.id.as_ref()),
			_ => None,
		},
	}
}

/// Draws the full-width `#000000` Top Bar (`48 px` at `>= 1100`, `96 px` two lines at `< 1100`).
pub(super) fn top_bar(parts: &FrameParts, window: &mut Window, cx: &mut App) -> AnyElement {
	let viewport = window.viewport_size().width;
	let two_lines = viewport < px(1100.);
	let compact = !two_lines && viewport < px(1280.);
	let (bar_bg, bar_ink, bar_border, row_h, narrow_h) = {
		let tokens = &cx.look().tokens;
		(tokens.surface.bar, tokens.surface.bar_ink, tokens.bar.border, tokens.size.bar_h, tokens.size.bar_h_narrow)
	};

	let (date_str, clock_str) = bar_datetime(parts.now);
	let date_px = if compact { px(6.) } else { px(10.) };
	let date_el = div()
		.flex_none()
		.h(px(WORD_H))
		.px(date_px)
		.flex()
		.items_center()
		.child(Words::new(date_str, Role::Count, bar_ink).named("top-bar", "date"));
	let clock_el = div()
		.flex_none()
		.h(px(WORD_H))
		.px(date_px)
		.flex()
		.items_center()
		.child(Words::new(clock_str, Role::Count, bar_ink).named("top-bar", "clock"));

	let nav_strip = nav_tabs(parts, two_lines || compact, window, cx);
	let actions = page_actions(parts, two_lines || compact, window, cx);
	let zoom = zoom_word(parts, window, cx);
	let files = file_tree_word(parts, window, cx);
	let noise = noise_word(parts, window, cx);
	let menu = app_menu(parts, window, cx);

	if two_lines {
		let line_one = h_flex()
			.w_full()
			.h(row_h)
			.px(px(2.))
			.pl(px(TRAFFIC_GUTTER))
			.items_center()
			.border_b_1()
			.border_color(bar_border)
			.child(date_el)
			.child(drag_spacer())
			.children(actions)
			.children(files)
			.child(clock_el);
		let line_two = h_flex()
			.w_full()
			.h(row_h)
			.px(px(4.))
			.items_center()
			.child(nav_strip)
			.children(zoom)
			.children(noise)
			.child(menu);
		return v_flex()
			.id(reg("top-bar"))
			.w_full()
			.h(narrow_h)
			.flex_none()
			.bg(bar_bg)
			.child(line_one)
			.child(line_two)
			.test_support()
			.into_any_element();
	}

	h_flex()
		.id(reg("top-bar"))
		.w_full()
		.h(row_h)
		.flex_none()
		.pl(px(TRAFFIC_GUTTER))
		.pr(px(4.))
		.items_center()
		.bg(bar_bg)
		.child(nav_strip)
		.children(actions)
		.children(files)
		.children(zoom)
		.children(noise)
		.child(date_el)
		.child(clock_el)
		.child(menu)
		.test_support()
		.into_any_element()
}

/// Empty flexible region in the top bar that drags the window natively.
fn drag_spacer() -> AnyElement {
	div().flex_1().min_w(px(4.)).h_full().window_control_area(WindowControlArea::Drag).into_any_element()
}

/// Home, open Space tabs (with inline `›` crumb on the lit space), `+`, Study, and Ask.
/// Owns the remaining bar width (`flex_1().min_w_0()`) so space tabs shrink cleanly without ever
/// overlapping the right-side page actions.
fn nav_tabs(parts: &FrameParts, compact: bool, window: &mut Window, cx: &mut App) -> AnyElement {
	let lit_space = active_space_id(parts);
	let home_lit = parts.place == Place::Home;
	let study_lit = parts.place == Place::Study;
	let ask_lit = matches!(parts.place, Place::Ask(_));
	let plus_lit = lit_space.is_none() && matches!(parts.place, Place::NoSpace(_) | Place::SavedLesson(_) | Place::Deadline(_) | Place::CheatSheet(_));

	let tab_px = if compact { px(8.) } else { px(12.) };
	let home = top_tab("home", "Home", home_lit, tab_px, go_to(&parts.frame, Place::Home, window), cx);
	let study = top_tab("study", "Study", study_lit, tab_px, go_to(&parts.frame, Place::Study, window), cx);
	let ask = top_tab("ask", "Ask", ask_lit, tab_px, go_to(&parts.frame, Place::Ask(None), window), cx);

	let max_tab_w = if compact { px(96.) } else { px(240.) };
	let spaces: Vec<AnyElement> = parts
		.spaces
		.iter()
		.map(|space| {
			let lit = lit_space == Some(space.id.as_ref());
			space_tab(parts, space, lit, max_tab_w, compact, window, cx)
		})
		.collect();

	let spaces_strip = h_flex().h_full().min_w_0().flex_shrink(1.).items_end().overflow_hidden().children(spaces);
	let plus = plus_tab(parts, plus_lit, compact, window, cx);
	h_flex()
		.flex_1()
		.h_full()
		.min_w_0()
		.items_end()
		.overflow_hidden()
		.child(home)
		.child(spaces_strip)
		.child(plus)
		.child(study)
		.child(ask)
		.child(drag_spacer())
		.into_any_element()
}

/// A plain navigation tab (Home, Study, Ask): lit sits on the page's background color with page ink.
fn top_tab(
	thing: &str,
	label: &'static str,
	lit: bool,
	pad_x: Pixels,
	on_click: impl Fn(&gpui_kit::ClickEvent, &mut Window, &mut App) + 'static,
	cx: &App,
) -> AnyElement {
	let tokens = &cx.look().tokens;
	let fg = if lit { tokens.text.one } else { tokens.bar.ink };
	let mut key = Key::new(ctl("nav", thing), KeyKind::Bar)
		.h(px(TAB_H))
		.px(pad_x)
		.corner(px(0.))
		.selected(lit)
		.child(if lit { Words::new(label, Role::Ui, fg).named("nav", thing).medium() } else { Words::new(label, Role::Ui, fg).named("nav", thing) })
		.on_click(on_click);
	if lit {
		key = key.fill(tokens.surface.page);
	}
	key.into_any_element()
}

/// One open space tab: 8 px color square + name; when lit, sits on a solid block of its space color
/// with `#0c0c0c` dark ink, followed on the same block by any deeper page crumb (`› Title`).
fn space_tab(parts: &FrameParts, space: &Space, lit: bool, max_w: Pixels, compact: bool, window: &mut Window, cx: &mut App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let thing = format!("space-{}", space.id);
	let menu_id = format!("space-more:{}", space.id);
	let progress = Place::Space { id: space.id.clone(), page: SpacePage::Progress };
	let fill = tokens.spaces[space.color_index % tokens.spaces.len()].fill;
	let ink = if lit { tokens.text.on_space } else { tokens.bar.ink };
	let sq = if lit { div().size(px(8.)).flex_none().bg(ink) } else { square(space.color_index, cx) };
	let name = Words::new(space.name.clone(), Role::Ui, ink).named("nav", &thing).cut();
	let name = if lit { name.medium() } else { name };
	let pad_x = if compact { px(8.) } else { px(12.) };
	let mut tab = Key::new(ctl("nav", &thing), KeyKind::Bar)
		.h(px(TAB_H))
		.px(pad_x)
		.gap(px(6.))
		.corner(px(0.))
		.min_w_0()
		.flex_shrink(1.)
		.max_w(max_w)
		.selected(lit)
		.child(sq)
		.child(div().min_w_0().flex_shrink(1.).flex().child(name))
		.on_click(go_to(&parts.frame, progress, window));
	if lit {
		tab = tab.fill(fill);
	}
	let crumb = lit.then(|| active_crumb(parts, (ink, fill), compact, window, cx)).flatten();
	let more = space_more_anchor(&parts.frame, space, &menu_id, window, cx);
	let right_id = menu_id.clone();
	let group = h_flex()
		.h(px(TAB_H))
		.items_center()
		.when(lit, |el| el.flex_none().bg(fill))
		.when(!lit, |el| el.min_w_0().flex_shrink(1.).max_w(max_w))
		.on_mouse_down(MouseButton::Right, move |_, window, cx| {
			cx.stop_propagation();
			let _ = popup::open(&right_id, window, cx);
		})
		.child(tab)
		.children(crumb)
		.child(more);
	group.into_any_element()
}

/// Zero-size invisible anchor for a space tab's right-click More menu (`Close space`, `Delete space`),
/// keeping the `space-more:<id>` popup registered for right-click and programmatic tests without
/// adding a duplicate Tab stop.
fn space_more_anchor(frame: &Entity<Frame>, space: &Space, menu_id: &str, window: &mut Window, cx: &mut App) -> AnyElement {
	#[derive(IntoElement)]
	struct AnchorTrigger(bool);
	impl Selectable for AnchorTrigger {
		fn selected(mut self, s: bool) -> Self {
			self.0 = s;
			self
		}
		fn is_selected(&self) -> bool {
			self.0
		}
	}
	impl RenderOnce for AnchorTrigger {
		fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
			div().w(px(0.)).h(px(1.))
		}
	}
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
	menu::menu(SharedString::from(menu_id.to_owned()), AnchorTrigger(false), Anchor::TopLeft, items, window, cx)
}

/// The `+` tab (`ctl:nav:add-space`): opens Add a space directly when no closed spaces or unspaced
/// lessons exist; otherwise opens `add-space-menu`. Carries any no-space crumb when lit.
fn plus_tab(parts: &FrameParts, lit: bool, narrow: bool, window: &mut Window, cx: &mut App) -> AnyElement {
	let (page_bg, fg) = {
		let tokens = &cx.look().tokens;
		(tokens.surface.page, if lit { tokens.text.one } else { tokens.bar.ink })
	};
	let tip = if parts.closed_spaces.is_empty() { "Study something new or add a space" } else { "Study something new, add a space or reopen a closed one" };
	let mut trigger = Key::new(ctl("nav", "add-space"), KeyKind::Bar)
		.h(px(TAB_H))
		.px(px(10.))
		.corner(px(0.))
		.selected(lit)
		.tip(tip)
		.child(PixelIcon::new(PixelGlyph::Plus).color(fg));
	if lit {
		trigger = trigger.fill(page_bg);
	}
	let plus_el = if parts.closed_spaces.is_empty() && !parts.has_no_space_lessons {
		let frame = parts.frame.clone();
		trigger.on_click(move |_, window, cx| frame.update(cx, |frame, cx| frame.open_add_space(window, cx))).into_any_element()
	} else {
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
		menu::hanging("add-space-menu", trigger, Anchor::TopLeft, items, window, cx)
	};
	let crumb = lit.then(|| active_crumb(parts, (fg, page_bg), narrow, window, cx)).flatten();
	h_flex()
		.flex_none()
		.h(px(TAB_H))
		.items_center()
		.when(lit, |el| el.bg(page_bg))
		.child(plus_el)
		.children(crumb)
		.into_any_element()
}

/// Inline `›` crumb drawn on the lit space block (or lit `+` block) for deeper pages.
fn active_crumb(parts: &FrameParts, (ink, block_bg): (Hsla, Hsla), narrow: bool, window: &mut Window, cx: &mut App) -> Option<AnyElement> {
	let inner = match &parts.head {
		Head::Lesson { lesson, .. } => Some(lesson_bar_crumb(lesson, (ink, block_bg), narrow, window, cx)),
		Head::Deadline(info) => Some(deadline_crumb(info, ink, narrow)),
		Head::CheatSheet { deadline_id, deadline_name, .. } => Some(cheat_sheet_bar_crumb(&parts.frame, deadline_id, deadline_name, (ink, block_bg), narrow, window)),
		Head::Mock { mock, .. } => Some(mock_bar_crumb(&parts.frame, mock, (ink, block_bg), narrow, window, cx)),
		Head::Named { title } if matches!(parts.place, Place::NoSpace(_)) => {
			Some(div().max_w(px(160.)).min_w_0().pr(px(10.)).child(Words::new(title.clone(), Role::Ui, ink).named("head", "where").medium().cut()).into_any_element())
		}
		_ => None,
	}?;
	Some(
		h_flex()
			.min_w_0()
			.flex_shrink(1.)
			.items_center()
			.gap(px(4.))
			.pr(px(8.))
			.child(Words::new("›", Role::Ui, ink).named("top-bar", "crumb-sep"))
			.child(inner)
			.into_any_element(),
	)
}

fn deadline_crumb(info: &DeadlineHead, ink: Hsla, narrow: bool) -> AnyElement {
	div()
		.max_w(px(if narrow { 130. } else { 180. }))
		.min_w_0()
		.child(Words::new(info.title.clone(), Role::Ui, ink).named("head", "where").medium().cut())
		.into_any_element()
}

/// Page-specific right-side flat bar words.
fn page_actions(parts: &FrameParts, narrow: bool, window: &mut Window, cx: &mut App) -> Option<AnyElement> {
	match &parts.head {
		Head::Space { space, .. } => {
			let edit_frame = parts.frame.clone();
			let edit_id = space.id.clone();
			let edit = bar_word("head", "edit-space", "Edit space", false, cx)
				.on_click(move |_, window, cx| edit_frame.update(cx, |frame, cx| frame.open_edit_space(edit_id.clone(), window, cx)));
			Some(edit.into_any_element())
		}
		Head::Lesson { lesson, plugins, .. } => Some(lesson_bar_actions(lesson, plugins.as_ref(), narrow, window, cx)),
		Head::Mock { mock, .. } => mock_bar_clock(mock, cx),
		Head::Deadline(info) => {
			let sheet_btn = (!info.is_interview).then(|| {
				bar_word("head", "deadline-sheet", "Cheat sheet", false, cx)
					.on_click(go_to(&parts.frame, Place::CheatSheet(info.deadline_id.clone()), window))
			});
			let d_edit = info.detail.clone();
			let edit_btn = bar_word("head", "edit-deadline", "Edit deadline", false, cx)
				.on_click(move |_, window, cx| d_edit.update(cx, |d, cx| d.open_edit(window, cx)));
			Some(h_flex().flex_none().items_center().children(sheet_btn).child(edit_btn).into_any_element())
		}
		Head::CheatSheet { can_export, printing, page, .. } => cheat_sheet_bar_actions(
			SheetHeadProps { can_export: *can_export, printing: *printing, page },
			cx,
		),
		Head::Home | Head::Named { .. } => None,
	}
}

/// Quick File Tree (`⌘B`) toggle word (`ctl:head:file-tree`).
fn file_tree_word(parts: &FrameParts, window: &Window, cx: &App) -> Option<AnyElement> {
	if parts.spaces.is_empty() {
		return None;
	}
	let open = parts.file_tree.read(cx).open;
	Some(
		bar_word("head", "file-tree", "Files", open, cx)
			.tip("File Tree")
			.on_click(act(&parts.frame, window, Frame::toggle_file_tree))
			.into_any_element(),
	)
}

/// Magnifier zoom reset word (`ctl:head:zoom`), visible only while zoom != 100%.
fn zoom_word(parts: &FrameParts, window: &Window, cx: &App) -> Option<AnyElement> {
	if parts.magnifier_zoom <= 1. {
		return None;
	}
	let bar = cx.look().tokens.bar;
	let label = magnifier::zoom_label(parts.magnifier_zoom);
	Some(
		Key::new(ctl("head", "zoom"), KeyKind::Bar)
			.h(px(WORD_H))
			.px(px(10.))
			.corner(px(0.))
			.tip("Back to 100%")
			.child(Words::new(label, Role::Count, bar.ink).named("head", "zoom"))
			.on_click(act(&parts.frame, window, Frame::reset_magnifier))
			.into_any_element(),
	)
}

/// Brown noise toggle word (`ctl:nav:noise`), hidden while Sounds is off, solid ink block while playing.
fn noise_word(parts: &FrameParts, window: &Window, cx: &App) -> Option<AnyElement> {
	if !parts.sounds_on {
		return None;
	}
	Some(
		bar_word("nav", "noise", "Noise", parts.noise_playing, cx)
			.on_click(act(&parts.frame, window, Frame::toggle_noise))
			.into_any_element(),
	)
}

/// App Menu word (`ctl:nav:app`), solid ink block while open or on Settings.
fn app_menu(parts: &FrameParts, window: &mut Window, cx: &mut App) -> AnyElement {
	let lit = parts.place == Place::Settings || popup::is_shown("app-menu", cx);
	let trigger = bar_word("nav", "app", "Menu", lit, cx);
	let items = APP_MENU
		.into_iter()
		.map(|(name, icon, id)| {
			let thing = name.to_lowercase().replace(' ', "-");
			let fired = id.and_then(keymap::action).and_then(|action| action.fired());
			let frame = parts.frame.clone();
			MenuItem {
				id: thing.into(),
				lead: MenuLead::Icon(icon),
				label: name.into(),
				hint: id.and_then(keys::hint),
				tip: None,
				danger: false,
				on_pick: Rc::new(move |window, cx| {
					if let Some(action) = &fired {
						window.dispatch_action(action.boxed_clone(), cx);
					} else if name == "Release notes" {
						frame.update(cx, |frame, cx| frame.show_whats_new(None, window, cx));
					} else if name == "Report a bug" {
						crate::os::bug_report::open();
					} else if name == "Open godspeed Folder" {
						frame.read(cx).open_godspeed_folder();
					}
				}),
			}
		})
		.collect();
	menu::hanging("app-menu", trigger, Anchor::TopRight, items, window, cx)
}
