//! Top-bar hanging menus (`+`, `Menu`, right-click space menu) and right-side bar controls
//! (page actions, Zoom, `Files ⌘B`, `Noise`).

use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::base::Selectable;
use gpui_kit::component::h_flex;
use gpui_kit::prelude::*;
use gpui_kit::{Anchor, AnyElement, App, Entity, Hsla, SharedString, Window, div, px};

use super::super::bar_find::{BarFind, bar_find};
use super::super::lesson_head::lesson_bar_actions;
use super::super::mock::mock_bar_clock;
use super::{TAB_H, WORD_H, active_crumb, bar_word, fade_on_change};
use crate::frame::{Frame, act, go_to};
use crate::kit::cheat_sheet::head::{SheetHeadProps, cheat_sheet_bar_actions};
use crate::kit::files_tab::cards::linked_folder_button;
use crate::kit::keymap;
use crate::kit::keys::{self, Key, KeyKind};
use crate::kit::menu::{self, MenuItem, MenuLead};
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

const APP_MENU: [(&str, IconName, Option<&str>); 6] = [
	("Settings", IconName::Settings, Some("open-settings")),
	("Search lessons", IconName::Search, Some("sessions-search")),
	("Keyboard shortcuts", IconName::Keyboard, Some("shortcuts")),
	("Release notes", IconName::FileText, None),
	("Report a bug", IconName::Bug, None),
	("Open godspeed Folder", IconName::FolderOpen, None),
];

pub(super) struct PlusTabCfg {
	pub(super) lit: bool,
	pub(super) has_marker: bool,
	pub(super) lit_ink: Hsla,
	pub(super) crumb_op: f32,
	pub(super) narrow: bool,
}

pub(super) fn space_more_anchor(frame: &Entity<Frame>, space: &Space, menu_id: &str, window: &mut Window, cx: &mut App) -> AnyElement {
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

/// The `+` tab (`ctl:nav:add-space`): opens the hanging `add-space-menu` offering Study something
/// new (`⌘N`), Add a space, any closed spaces to reopen, and Lessons with no space.
pub(super) fn plus_tab(parts: &FrameParts, cfg: PlusTabCfg, window: &mut Window, cx: &mut App) -> AnyElement {
	let PlusTabCfg { lit, has_marker, lit_ink, crumb_op, narrow } = cfg;
	let (page_bg, fg) = {
		let tokens = &cx.look().tokens;
		(tokens.surface.page, if lit { lit_ink } else { tokens.bar.ink })
	};
	let tip = if parts.closed_spaces.is_empty() { "Study something new or add a space" } else { "Study something new, add a space or reopen a closed one" };
	let mut trigger = Key::new(ctl("nav", "add-space"), KeyKind::Bar)
		.h(px(TAB_H))
		.px(px(10.))
		.corner(px(0.))
		.tip(tip)
		.child(PixelIcon::new(PixelGlyph::Plus).color(fg));
	if lit && has_marker {
		trigger = trigger.slid(true);
	} else if lit {
		trigger = trigger.selected(true).fill(page_bg);
	}
	let study_frame = parts.frame.clone();
	let new_frame = parts.frame.clone();
	let mut items = vec![
		MenuItem {
			id: "study-new".into(),
			lead: MenuLead::Pixel(PixelGlyph::PencilSmall),
			label: "Study something new".into(),
			hint: keys::hint("new-session"),
			tip: None,
			danger: false,
			on_pick: Rc::new(move |_, cx| study_frame.update(cx, |frame, cx| frame.go(Place::Study, cx))),
		},
		MenuItem {
			id: "new-space".into(),
			lead: MenuLead::Pixel(PixelGlyph::Plus),
			label: "Add a space".into(),
			hint: None,
			tip: None,
			danger: false,
			on_pick: Rc::new(move |window, cx| new_frame.update(cx, |frame, cx| frame.open_add_space(window, cx))),
		},
	];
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
	let plus_el = menu::hanging("add-space-menu", trigger, Anchor::TopLeft, items, window, cx);
	let crumb = lit.then(|| active_crumb(parts, (fg, page_bg), crumb_op, narrow, window, cx)).flatten();
	h_flex()
		.flex_none()
		.h_full()
		.items_center()
		.when(lit && !has_marker, |el| el.bg(page_bg))
		.child(plus_el)
		.children(crumb)
		.into_any_element()
}

pub(super) fn page_actions(parts: &FrameParts, narrow: bool, window: &mut Window, cx: &mut App) -> Option<AnyElement> {
	let page_words = match &parts.bar_page {
		Some(BarPage::Files(files)) => files_bar_words(files, narrow, window, cx),
		Some(BarPage::Graph(graph)) => graph_bar_words(graph, narrow, cx),
		None => None,
	};
	match &parts.head {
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
		Head::Named { .. } => page_words.map(|(words, _)| words),
		Head::Home => None,
	}
}

/// Quick File Tree (`Files ⌘B`) toggle word (`ctl:head:file-tree`) with shortcut `KeyHint` badge.
pub(super) fn file_tree_word(parts: &FrameParts, window: &Window, cx: &App) -> Option<AnyElement> {
	if parts.spaces.is_empty() {
		return None;
	}
	let open = parts.file_tree.read(cx).open;
	let bar = cx.look().tokens.bar;
	let fg = if open { bar.fill } else { bar.ink };
	let hint = keys::keycap("toggle-file-tree", fg, "head", "file-tree-key");
	let mut key = Key::new(ctl("head", "file-tree"), KeyKind::Bar)
		.h(px(WORD_H))
		.px(px(10.))
		.gap(px(6.))
		.corner(px(0.))
		.selected(open)
		.tip("File Tree")
		.child(Words::new("Files", Role::Ui, fg).named("head", "file-tree"))
		.children(hint)
		.on_click(act(&parts.frame, window, Frame::toggle_file_tree));
	if open {
		key = key.fill(bar.ink);
	}
	Some(key.into_any_element())
}

pub(super) fn zoom_word(parts: &FrameParts, window: &mut Window, cx: &mut App) -> Option<AnyElement> {
	if parts.magnifier_zoom <= 1. {
		return None;
	}
	let label = magnifier::zoom_label(parts.magnifier_zoom);
	let op = fade_on_change("zoom", "on".into(), window, cx);
	let bar = cx.look().tokens.bar;
	Some(
		Key::new(ctl("head", "zoom"), KeyKind::Bar)
			.h(px(WORD_H))
			.px(px(10.))
			.corner(px(0.))
			.opacity(op)
			.tip("Back to 100%")
			.child(Words::new(label, Role::Count, bar.ink).named("head", "zoom"))
			.on_click(act(&parts.frame, window, Frame::reset_magnifier))
			.into_any_element(),
	)
}

pub(super) fn noise_word(parts: &FrameParts, window: &Window, cx: &App) -> Option<AnyElement> {
	if !parts.sounds_on {
		return None;
	}
	Some(
		bar_word("nav", "noise", "Noise", parts.noise_playing, cx)
			.on_click(act(&parts.frame, window, Frame::toggle_noise))
			.into_any_element(),
	)
}

pub(super) fn app_menu(parts: &FrameParts, window: &mut Window, cx: &mut App) -> AnyElement {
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

/// The Files page's words (`files-page.tsx` BarActions): Find while it has files, then the linked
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
			if busy { key.opacity(0.5) } else { key.on_click(move |_, _, cx| files.update(cx, FilesPage::pick_folder_to_link)) }.into_any_element()
		}
	};
	let add = {
		let files = files.clone();
		let key = bar_word("files", "add-files", "Add files", false, cx);
		if busy { key.opacity(0.5) } else { key.on_click(move |_, _, cx| files.update(cx, FilesPage::pick_files_to_add)) }
	};
	Some((h_flex().flex_none().items_center().children(find).child(folder).child(add).into_any_element(), false))
}

/// The Graph page's words (`graph-bar.tsx`): Find while it has facts, and with no space Add files,
/// which gives way while Find is open.
fn graph_bar_words(graph: &Entity<GraphPage>, narrow: bool, cx: &App) -> Option<(AnyElement, bool)> {
	let page = graph.read(cx);
	let has_facts = page.data.ready().is_some_and(|data| !data.facts.is_empty());
	let (finding, field) = (page.find_open, page.find_input.clone());
	let import = (page.scope.is_none() && !finding).then(|| {
		let key = bar_word("graph", "import-notes", if page.importing { "Adding…" } else { "Add files" }, false, cx);
		let graph = graph.clone();
		if page.importing { key.opacity(0.5) } else { key.on_click(move |_, _, cx| graph.update(cx, GraphPage::pick_import_notes)) }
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
