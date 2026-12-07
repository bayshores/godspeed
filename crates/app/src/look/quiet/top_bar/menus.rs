//! Top-bar hanging menus (`+`, `Menu`, space options menu) and right-side bar controls
//! (page actions, Zoom, `Files ⌘B`, active `Noise` chip).

use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::base::Selectable;
use gpui_kit::component::{Icon, h_flex};
use gpui_kit::prelude::*;
use gpui_kit::{Anchor, AnyElement, App, Entity, Hsla, SharedString, Window, div, px};

use super::super::bar_find::{BarFind, bar_find};
use super::super::lesson_head::{lesson_bar_actions, talk_bar_actions};
use super::super::mock::mock_bar_actions;
use super::{bar_word, fade_on_change};
use crate::frame::{Frame, act, go_to};
use crate::kit::cheat_sheet::head::{SheetHeadProps, cheat_sheet_bar_actions};
use crate::kit::files_tab::cards::linked_folder_button;
use crate::kit::keymap;
use crate::kit::keys::{self, Key, KeyKind};
use crate::kit::menu::{self, MenuEnd, MenuItem};
use crate::kit::pixel_icon::{PixelGlyph, PixelIcon};
use crate::kit::popup;
use crate::kit::words::{Role, Words};
use crate::kit::ctl;
use crate::look::ActiveLook as _;
use crate::look::compose::{BarPage, FrameParts, Head};
use crate::magnifier;
use crate::pages::files::FilesPage;
use crate::pages::graph::GraphPage;
use crate::pages::{Place, SpacePage};
use crate::records::Read;
use crate::records::spaces::Space;

const APP_MENU: [(&str, Option<&str>); 6] = [
	("Settings", Some("open-settings")),
	("Search sessions", Some("sessions-search")),
	("Keyboard shortcuts", Some("shortcuts")),
	("Release notes", None),
	("Report a bug", None),
	("Open godspeed Folder", None),
];

pub(super) fn space_more_control(
	frame: &Entity<Frame>,
	space: &Space,
	menu_id: &str,
	(visible, lit, has_marker, ink, fill): (bool, bool, bool, Hsla, Hsla),
	window: &mut Window,
	cx: &mut App,
) -> AnyElement {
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
	impl popup::Trigger for AnchorTrigger {}
	impl RenderOnce for AnchorTrigger {
		fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
			div().w(px(0.)).h(px(0.))
		}
	}
	let (edit_frame, edit_id) = (frame.clone(), space.id.clone());
	let sync_frame = frame.clone();
	let (finder_frame, finder_id) = (frame.clone(), space.id.clone());
	let (del_frame, del_id, del_name) = (frame.clone(), space.id.clone(), space.name.clone());
	let mut items = vec![
		MenuItem {
			id: "edit-space".into(),
			square: None,
			label: "Edit space".into(),
			end: None,
			danger: false,
			on_pick: Rc::new(move |window, cx| edit_frame.update(cx, |frame, cx| frame.open_edit_space(edit_id.clone(), window, cx))),
		},
		MenuItem {
			id: "sync-space-files".into(),
			square: None,
			label: "Sync files now".into(),
			end: None,
			danger: false,
			on_pick: Rc::new(move |window, cx| sync_frame.update(cx, |frame, cx| frame.show_sync_dialog(window, cx))),
		},
	];
	if space.linked_folder.is_some() {
		items.push(MenuItem {
			id: "show-in-finder".into(),
			square: None,
			label: format!("Show in {}", crate::kit::files_tab::model::file_browser_name()).into(),
			end: None,
			danger: false,
			on_pick: Rc::new(move |_, cx| finder_frame.read(cx).show_space_in_finder(&finder_id, cx)),
		});
	}
	items.push(MenuItem {
		id: "delete-space".into(),
		square: None,
		label: "Delete space".into(),
		end: None,
		danger: true,
		on_pick: Rc::new(move |window, cx| del_frame.update(cx, |frame, cx| frame.ask_delete_space(del_id.clone(), del_name.clone(), window, cx))),
	});
	let id = SharedString::from(menu_id.to_owned());
	if !visible {
		return menu::hanging(id, AnchorTrigger(false), Anchor::TopRight, items, window, cx);
	}
	let tokens = &cx.look().tokens;
	let open = popup::is_shown(menu_id, cx);
	let icon_color = if open && !lit { tokens.bar.fill } else { ink };
	let mut trigger = Key::new(ctl("nav", &format!("space-more-{}", space.id)), KeyKind::Bar)
		.flex_none()
		.w(px(28.))
		.h(tokens.size.bar_word_h())
		.justify_center()
		.corner(px(0.))
		.tip("Space options")
		.child(PixelIcon::new(PixelGlyph::More).color(icon_color));
	if lit && has_marker {
		trigger = trigger.slid(true);
	} else if lit {
		trigger = trigger.selected(open).fill(fill);
	} else if open {
		trigger = trigger.selected(true).fill(tokens.bar.ink);
	}
	menu::hanging(id, trigger, Anchor::TopRight, items, window, cx)
}

/// The `+` tab (`ctl:nav:add-space`): opens Add a space directly when no closed spaces exist, or
/// opens the hanging `add-space-menu` offering Add a space and any closed spaces to reopen.
pub(super) fn plus_tab(parts: &FrameParts, window: &mut Window, cx: &mut App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let fg = tokens.bar.ink;
	let tip = if parts.closed_spaces.is_empty() { "Add a space" } else { "Add a space or reopen a closed one" };
	let trigger = Key::new(ctl("nav", "add-space"), KeyKind::Bar)
		.h(tokens.size.bar_word_h())
		.px(px(10.))
		.corner(px(0.))
		.tip(tip)
		.child(PixelIcon::new(PixelGlyph::Plus).color(fg));
	let new_frame = parts.frame.clone();
	if parts.closed_spaces.is_empty() {
		return h_flex()
			.flex_none()
			.h_full()
			.items_center()
			.child(trigger.on_click(move |_, window, cx| new_frame.update(cx, |frame, cx| frame.open_add_space(window, cx))))
			.into_any_element();
	}
	let mut items = vec![MenuItem {
		id: "new-space".into(),
		square: None,
		label: "Add a space".into(),
		end: None,
		danger: false,
		on_pick: Rc::new(move |window, cx| new_frame.update(cx, |frame, cx| frame.open_add_space(window, cx))),
	}];
	for closed in parts.closed_spaces.iter() {
		let frame = parts.frame.clone();
		let id = closed.id.clone();
		items.push(MenuItem {
			id: format!("reopen-{}", closed.id).into(),
			square: Some(closed.color_index),
			label: closed.name.clone(),
			end: Some(MenuEnd::Word("Reopen".into())),
			danger: false,
			on_pick: Rc::new(move |_, cx| frame.update(cx, |frame, cx| frame.reopen_and_open_space(id.clone(), cx))),
		});
	}
	let plus_el = menu::hanging("add-space-menu", trigger, Anchor::TopLeft, items, window, cx);
	h_flex().flex_none().h_full().items_center().child(plus_el).into_any_element()
}

pub(super) fn page_actions(parts: &FrameParts, narrow: bool, window: &mut Window, cx: &mut App) -> Option<AnyElement> {
	let page_words = match &parts.bar_page {
		Some(BarPage::Files(files)) => files_bar_words(files, narrow, window, cx),
		Some(BarPage::Graph(graph)) => graph_bar_words(graph, narrow, cx),
		None => None,
	};
	match &parts.head {
		Head::Space { space, page: Some(SpacePage::Progress), .. } => Some(space_progress_bar_actions(parts, &space.id, narrow, window, cx)),
		Head::Space { space, page: Some(SpacePage::Graph), .. } => Some(space_graph_bar_actions(parts, &space.id, page_words, narrow, window, cx)),
		Head::Space { space, .. } => {
			let edit_frame = parts.frame.clone();
			let edit_id = space.id.clone();
			let edit = bar_word("head", "edit-space", "Edit space", false, cx)
				.on_click(move |_, window, cx| edit_frame.update(cx, |frame, cx| frame.open_edit_space(edit_id.clone(), window, cx)));
			if let Some((words, finding)) = page_words {
				// Open, Find takes the place of the page's other words.
				return Some(h_flex().flex_none().items_center().child(words).when(!finding, |el| el.child(edit)).into_any_element());
			}
			Some(edit.into_any_element())
		}
		Head::Lesson { lesson, plugins, sessions_open, .. } => Some(lesson_bar_actions(&parts.frame, lesson, plugins.as_ref(), *sessions_open, narrow, window, cx)),
		Head::Talk { ask, .. } => Some(talk_bar_actions(ask, !parts.spaces.is_empty(), window, cx)),
		Head::Mock { mock, .. } => mock_bar_actions(mock, cx),
		Head::Deadline(info) => {
			let d_edit = info.detail.clone();
			let edit_btn = bar_word("head", "edit-deadline", "Edit deadline", false, cx)
				.on_click(move |_, window, cx| d_edit.update(cx, |d, cx| d.open_edit(window, cx)));
			Some(edit_btn.into_any_element())
		}
		Head::CheatSheet { can_export, printing, page, .. } => cheat_sheet_bar_actions(
			SheetHeadProps { can_export: *can_export, printing: *printing, page },
			cx,
		),
		Head::Named => page_words.map(|(words, _)| words),
		Head::Home => (!parts.spaces.is_empty()).then(|| one_window_find_word(&parts.frame, narrow, cx)),
	}
}

fn space_progress_bar_actions(parts: &FrameParts, space_id: &SharedString, narrow: bool, window: &mut Window, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let bar = tokens.bar;
	let pad_x = if narrow { px(7.) } else { px(10.) };
	let left_word = if parts.space_has_files {
		let hint = (!narrow).then(|| keys::bar_keycap("toggle-file-tree", bar.ink, "head", "file-tree-key")).flatten();
		Key::new(ctl("head", "file-tree"), KeyKind::Bar)
			.h(tokens.size.bar_word_h())
			.px(pad_x)
			.gap(px(6.))
			.corner(px(0.))
			.aria_expanded(parts.space_files_open)
			.tip("Files")
			.child(Words::new("Files", Role::Ui, bar.ink).fixed().named("head", "file-tree"))
			.children(hint)
			.on_click(act(&parts.frame, window, Frame::toggle_file_tree))
	} else {
		let link_frame = parts.frame.clone();
		let link_id = space_id.clone();
		bar_word("head", "add-folder", "Add a folder", false, cx)
			.px(pad_x)
			.on_click(move |_, _, cx| link_frame.update(cx, |frame, cx| frame.link_folder_to_space(link_id.clone(), cx)))
	};
	let graph_hint = (!narrow).then(|| keys::bar_keycap("jump-graph", bar.ink, "head", "graph-key")).flatten();
	let graph_word = Key::new(ctl("head", "space-graph"), KeyKind::Bar)
		.h(tokens.size.bar_word_h())
		.px(pad_x)
		.gap(px(6.))
		.corner(px(0.))
		.tip("Graph")
		.child(Words::new("Graph", Role::Ui, bar.ink).fixed().named("head", "space-graph"))
		.children(graph_hint)
		.on_click(go_to(&parts.frame, Place::Space { id: space_id.clone(), page: SpacePage::Graph }, window));
	let find_word = one_window_find_word(&parts.frame, narrow, cx);
	h_flex().flex_none().items_center().child(left_word).child(graph_word).child(find_word).into_any_element()
}

fn space_graph_bar_actions(
	parts: &FrameParts,
	space_id: &SharedString,
	page_words: Option<(AnyElement, bool)>,
	narrow: bool,
	window: &mut Window,
	cx: &App,
) -> AnyElement {
	let tokens = &cx.look().tokens;
	let bar = tokens.bar;
	let pad_x = if narrow { px(7.) } else { px(10.) };
	let drawer_open = parts.file_tree.read(cx).open;
	let files_fg = if drawer_open { bar.fill } else { bar.ink };
	let files_hint = (!narrow).then(|| keys::bar_keycap("toggle-file-tree", files_fg, "head", "file-tree-key")).flatten();
	let mut files_word = Key::new(ctl("head", "file-tree"), KeyKind::Bar)
		.h(tokens.size.bar_word_h())
		.px(pad_x)
		.gap(px(6.))
		.corner(px(0.))
		.selected(drawer_open)
		.tip("File Tree")
		.child(Words::new("Files", Role::Ui, files_fg).fixed().named("head", "file-tree"))
		.children(files_hint)
		.on_click(act(&parts.frame, window, Frame::toggle_file_tree));
	if drawer_open {
		files_word = files_word.fill(bar.ink);
	}
	let graph_hint = (!narrow).then(|| keys::bar_keycap("jump-graph", bar.fill, "head", "graph-key")).flatten();
	let graph_word = Key::new(ctl("head", "space-graph"), KeyKind::Bar)
		.h(tokens.size.bar_word_h())
		.px(pad_x)
		.gap(px(6.))
		.corner(px(0.))
		.selected(true)
		.fill(bar.ink)
		.tip("Back to space")
		.child(Words::new("Graph", Role::Ui, bar.fill).fixed().named("head", "space-graph"))
		.children(graph_hint)
		.on_click(go_to(&parts.frame, Place::Space { id: space_id.clone(), page: SpacePage::Progress }, window));
	let (find_el, finding) = match page_words {
		Some((words, finding)) => (Some(words), finding),
		None => (None, false),
	};
	if finding {
		return h_flex().flex_none().items_center().children(find_el).into_any_element();
	}
	h_flex().flex_none().items_center().child(files_word).child(graph_word).children(find_el).into_any_element()
}

/// Magnifying glass + `⌘F` bar word for One Window Space (opens Files filter) and Home (opens Search).
fn one_window_find_word(frame: &Entity<Frame>, narrow: bool, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let bar = tokens.bar;
	let hint = (!narrow).then(|| keys::bar_keycap("find", bar.ink, "head", "find-key")).flatten();
	let f = frame.clone();
	Key::new(ctl("head", "find"), KeyKind::Bar)
		.h(tokens.size.bar_word_h())
		.px(if narrow { px(7.) } else { px(10.) })
		.gap(px(6.))
		.corner(px(0.))
		.tip("Find")
		.child(Icon::new(IconName::Search).size(px(14.)).text_color(bar.ink))
		.children(hint)
		.on_click(move |_, window, cx| f.update(cx, |frame, cx| frame.open_one_window_find(window, cx)))
		.into_any_element()
}

/// Quick File Tree (`Files ⌘B`) toggle word (`ctl:head:file-tree`) on non-One-Window pages.
pub(super) fn file_tree_word(parts: &FrameParts, compact: bool, window: &Window, cx: &App) -> Option<AnyElement> {
	if parts.spaces.is_empty()
		|| parts.place == Place::Home
		|| matches!(parts.place, Place::Space { page: SpacePage::Progress | SpacePage::Graph, .. } | Place::Mock { .. })
	{
		return None;
	}
	let open = parts.file_tree.read(cx).open;
	let tokens = &cx.look().tokens;
	let bar = tokens.bar;
	let fg = if open { bar.fill } else { bar.ink };
	let hint = keys::bar_keycap("toggle-file-tree", fg, "head", "file-tree-key");
	let mut key = Key::new(ctl("head", "file-tree"), KeyKind::Bar)
		.h(tokens.size.bar_word_h())
		.px(if compact { px(7.) } else { px(10.) })
		.gap(px(6.))
		.corner(px(0.))
		.selected(open)
		.tip("File Tree")
		.child(Words::new("Files", Role::Ui, fg).fixed().named("head", "file-tree"))
		.children(hint)
		.on_click(act(&parts.frame, window, Frame::toggle_file_tree));
	if open {
		key = key.fill(bar.ink);
	}
	Some(key.into_any_element())
}

pub(super) fn zoom_word(parts: &FrameParts, window: &mut Window, cx: &mut App) -> Option<AnyElement> {
	let text_zoomed = (parts.text_size - 1.).abs() > 0.01;
	let pinch_zoomed = parts.magnifier.zoom > 1. + 0.001;
	if !text_zoomed && !pinch_zoomed {
		return None;
	}
	let label = magnifier::zoom_label(parts.magnifier.zoom * parts.text_size);
	let op = fade_on_change("zoom", "on".into(), window, cx);
	let tokens = &cx.look().tokens;
	let bar = tokens.bar;
	Some(
		Key::new(ctl("head", "zoom"), KeyKind::Bar)
			.h(tokens.size.bar_word_h())
			.px(px(10.))
			.corner(px(0.))
			.opacity(op)
			.tip("Back to 100%")
			.child(Words::new(label, Role::Count, bar.ink).fixed().named("head", "zoom"))
			.on_click(act(&parts.frame, window, Frame::reset_text_size))
			.into_any_element(),
	)
}

pub(super) fn noise_word(parts: &FrameParts, compact: bool, window: &Window, cx: &App) -> Option<AnyElement> {
	if !parts.sounds_on || !parts.noise_playing {
		return None;
	}
	let mut key = bar_word("nav", "noise", "Noise", true, cx)
		.tip("Stop brown noise")
		.on_click(act(&parts.frame, window, Frame::toggle_noise));
	if compact {
		key = key.px(px(7.));
	}
	Some(key.into_any_element())
}

pub(super) fn app_menu(parts: &FrameParts, compact: bool, window: &mut Window, cx: &mut App) -> AnyElement {
	let lit = parts.place == Place::Settings || popup::is_shown("app-menu", cx);
	let mut trigger = bar_word("nav", "app", "Menu", lit, cx);
	if compact {
		trigger = trigger.px(px(7.));
	}
	let mut items: Vec<MenuItem> = APP_MENU
		.into_iter()
		.map(|(name, id)| {
			let thing = menu::slug(name);
			let fired = id.and_then(keymap::action).and_then(|action| action.fired());
			let frame = parts.frame.clone();
			MenuItem {
				id: thing.into(),
				square: None,
				label: name.into(),
				end: id.and_then(keys::hint).map(MenuEnd::Key),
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
	if parts.sounds_on {
		let frame = parts.frame.clone();
		let status = if parts.noise_playing { "On" } else { "Off" };
		items.insert(
			3,
			MenuItem {
				id: "noise".into(),
				square: None,
				label: "Noise".into(),
				end: Some(MenuEnd::Word(status.into())),
				danger: false,
				on_pick: Rc::new(move |_, cx| frame.update(cx, Frame::toggle_noise)),
			},
		);
	}
	menu::hanging("app-menu", trigger, Anchor::TopRight, items, window, cx)
}

/// The Files page's words: Find while it has files, then the linked
/// folder (or Link a folder) and Add files, which give way while Find is open.
fn files_bar_words(files: &Entity<FilesPage>, narrow: bool, window: &mut Window, cx: &mut App) -> Option<(AnyElement, bool)> {
	let page = files.read(cx);
	let Read::Ready(record) = &page.record else { return None };
	let (finding, busy, has_files) = (page.finding, page.busy, !record.files.is_empty());
	let (linked, status) = (record.linked_folder.clone(), record.folder_status.clone());
	let field = page.find_input.clone();
	let (open, close) = (files.clone(), files.clone());
	let find = has_files.then(|| {
		bar_find(
			BarFind {
				label: "Find a file",
				field: finding.then_some(&field),
				found: None,
				on_open: Rc::new(move |window, cx| open.update(cx, |files, cx| files.open_find(window, cx))),
				on_close: Rc::new(move |window, cx| close.update(cx, |files, cx| files.clear_find(window, cx))),
				narrow,
			},
			cx,
		)
	});
	if finding {
		return find.map(|find| (find, true));
	}
	let folder = match linked {
		Some(path) => linked_folder_button(bar_word("files", "linked-folder", "Linked folder", false, cx), files, path, &status, busy, window, cx),
		None => {
			let files = files.clone();
			let key = bar_word("files", "link-folder", "Link a folder", false, cx);
			if busy { key.disabled(true) } else { key.on_click(move |_, _, cx| files.update(cx, FilesPage::pick_folder_to_link)) }.into_any_element()
		}
	};
	let add = {
		let files = files.clone();
		let key = bar_word("files", "add-files", "Add files", false, cx);
		if busy { key.disabled(true) } else { key.on_click(move |_, _, cx| files.update(cx, FilesPage::pick_files_to_add)) }
	};
	Some((h_flex().flex_none().items_center().children(find).child(folder).child(add).into_any_element(), false))
}

/// The Graph page's words: Find while it has facts, and with no space Add files,
/// which gives way while Find is open.
fn graph_bar_words(graph: &Entity<GraphPage>, narrow: bool, cx: &App) -> Option<(AnyElement, bool)> {
	let page = graph.read(cx);
	let has_facts = page.data.ready().is_some_and(|data| !data.facts.is_empty());
	let (finding, field) = (page.find_open, page.find_input.clone());
	let import = (page.scope.is_none() && !finding).then(|| {
		let key = bar_word("graph", "import-notes", if page.importing { "Adding…" } else { "Add files" }, false, cx);
		let graph = graph.clone();
		if page.importing { key.disabled(true) } else { key.on_click(move |_, _, cx| graph.update(cx, GraphPage::pick_import_notes)) }
	});
	let (open, close) = (graph.clone(), graph.clone());
	let find = has_facts.then(|| {
		bar_find(
			BarFind {
				label: "Find a topic or fact",
				field: finding.then_some(&field),
				found: None,
				on_open: Rc::new(move |window, cx| open.update(cx, |graph, cx| graph.toggle_find(window, cx))),
				on_close: Rc::new(move |window, cx| close.update(cx, |graph, cx| graph.close_find(window, cx))),
				narrow,
			},
			cx,
		)
	});
	(find.is_some() || import.is_some()).then(|| (h_flex().flex_none().items_center().children(find).children(import).into_any_element(), finding))
}
