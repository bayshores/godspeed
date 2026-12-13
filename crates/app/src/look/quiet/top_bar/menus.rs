//! The top bar's menus (`+`, `Menu`, a space's `⋮`) and its keys at the right: the column toggles,
//! the page's own actions, the zoom, and `Noise` while it plays. Each is a bar tile, and none is
//! lit: the open tab is the bar's one lit thing.

use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::base::Selectable;
use gpui_kit::component::h_flex;
use gpui_kit::prelude::*;
use gpui_kit::{Anchor, AnyElement, App, Entity, Hsla, SharedString, Window, div, px};

use super::super::bar_find::{BarFind, bar_find};
use super::super::lesson_head::lesson_bar_actions;
use super::super::mock::mock_bar_actions;
use super::super::new_space::REOPEN;
use super::fade_on_change;
use crate::frame::{Frame, act, go_to};
use crate::kit::bar_tile;
use crate::kit::keymap;
use crate::kit::keys::{self, Key, KeyKind};
use crate::kit::menu::{self, MenuEnd, MenuItem};
use crate::kit::pixel_icon::{PixelGlyph, PixelIcon};
use crate::kit::{popup, search, teacher_sheet};
use crate::kit::words::{Role, Words};
use crate::kit::ctl;
use crate::look::ActiveLook as _;
use crate::look::compose::{BarPage, FrameParts, Head};
use crate::look::tokens::BAR_MORE_W;
use crate::magnifier;
use crate::pages::graph::GraphPage;
use crate::pages::{Place, SpacePage};
use crate::records::feed::Feed;
use crate::records::spaces::Space;

const APP_MENU: [(&str, Option<&str>); 5] = [
	("Settings", Some("open-settings")),
	("Keyboard shortcuts", Some("shortcuts")),
	("Release notes", None),
	("Report a bug", None),
	("Open godspeed Folder", None),
];

pub(super) fn space_more_control(
	frame: &Entity<Frame>,
	space: &Space,
	menu_id: &str,
	(visible, ink, more_op): (bool, Hsla, f32),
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
	let (color_frame, color_id) = (frame.clone(), space.id.clone());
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
			id: "space-color".into(),
			square: None,
			label: "Color".into(),
			end: None,
			danger: false,
			on_pick: Rc::new(move |window, cx| color_frame.update(cx, |frame, cx| frame.open_space_color(color_id.clone(), window, cx))),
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
	let trigger = Key::new(ctl("nav", &format!("space-more-{}", space.id)), KeyKind::Bar)
		.flex_none()
		.w(px(BAR_MORE_W))
		.h(tokens.size.bar_tile_h())
		.justify_center()
		.corner(tokens.radius.key)
		.tip("Space options")
		.child(div().opacity(more_op).child(PixelIcon::new(PixelGlyph::More).rotate(90).color(ink)));
	menu::hanging(id, trigger, Anchor::TopRight, items, window, cx)
}

/// The `+` tab (`ctl:nav:add-space`): opens Add a space directly when no closed spaces exist, or
/// opens the hanging `add-space-menu` offering Add a space and any closed spaces to reopen.
pub(super) fn plus_tab(parts: &FrameParts, window: &mut Window, cx: &mut App) -> AnyElement {
	let tip = if parts.closed_spaces.is_empty() { "Add a space" } else { "Add a space or reopen a closed one" };
	let trigger = bar_tile::icon("nav", "add-space", IconName::Plus, tip, cx);
	let new_frame = parts.frame.clone();
	if parts.closed_spaces.is_empty() {
		return trigger.on_click(move |_, window, cx| new_frame.update(cx, |frame, cx| frame.open_add_space(window, cx))).into_any_element();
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
			end: Some(MenuEnd::Word(REOPEN.into())),
			danger: false,
			on_pick: Rc::new(move |_, cx| frame.update(cx, |frame, cx| frame.reopen_and_open_space(id.clone(), cx))),
		});
	}
	menu::hanging("add-space-menu", trigger, Anchor::TopLeft, items, window, cx)
}

/// The page's words, with `wide` how far their room has traveled from the compact look's to the wide
/// look's.
pub(super) fn page_actions(parts: &FrameParts, wide: f32, window: &mut Window, cx: &mut App) -> Option<AnyElement> {
	let page_words = match &parts.bar_page {
		Some(BarPage::Graph(graph)) => graph_bar_words(graph, wide, cx),
		None => None,
	};
	match &parts.head {
		Head::Space { space, page: Some(SpacePage::Progress), .. } => Some(space_progress_bar_actions(parts, &space.id, wide, window, cx)),
		Head::Space { space, page: Some(SpacePage::Graph), .. } => Some(space_graph_bar_actions(parts, &space.id, page_words, wide, window, cx)),
		Head::Space { space, .. } => {
			let edit_frame = parts.frame.clone();
			let edit_id = space.id.clone();
			let edit = bar_tile::words("head", "edit-space", "Edit space", cx)
				.on_click(move |_, window, cx| edit_frame.update(cx, |frame, cx| frame.open_edit_space(edit_id.clone(), window, cx)));
			if let Some((words, finding)) = page_words {
				// Open, Find takes the place of the page's other words.
				return Some(h_flex().flex_none().items_center().gap(px(bar_tile::GAP)).child(words).when(!finding, |el| el.child(edit)).into_any_element());
			}
			Some(edit.into_any_element())
		}
		Head::Lesson { space, lesson, plugins } => {
			let graph = space.as_ref().map(|sp| graph_word(&parts.frame, &sp.id, (false, wide), window, cx).into_any_element());
			Some(lesson_bar_actions(lesson, plugins.as_ref(), graph, parts.has_right_column, wide, cx))
		}
		Head::Mock { mock, .. } => mock_bar_actions(mock, cx),
		Head::Deadline(info) => {
			let d_edit = info.detail.clone();
			let edit_btn = bar_tile::words("head", "edit-deadline", "Edit deadline", cx)
				.on_click(move |_, window, cx| d_edit.update(cx, |d, cx| d.open_edit(window, cx)));
			Some(edit_btn.into_any_element())
		}
		Head::Named => page_words.map(|(words, _)| words),
		Head::NewSpace => None,
	}
}

/// The left column's toggle (`ctl:head:file-tree`, `⌘B`): on every screen but a mock, the "+"
/// page, and a chat in no space (which has no space or left rail). It is never lit; its column
/// shows whether it is open, and on a space's page, where it opens the Chats and files sheet, it
/// shows pressed while the sheet is open.
pub(super) fn left_column_toggle(parts: &FrameParts, cx: &App) -> Option<AnyElement> {
	if matches!(parts.place, Place::Mock { .. } | Place::NewSpace) || matches!(parts.head, Head::Lesson { space: None, .. }) {
		return None;
	}
	let tip = if parts.spaces.is_empty() { "Chats" } else { "Chats and files" };
	let toggle_frame = parts.frame.clone();
	let key = bar_tile::icon("head", "file-tree", IconName::PanelLeft, tip, cx)
		.aria_expanded(parts.left_col_open)
		.pending(parts.left_col_open && matches!(parts.place, Place::Space { page: SpacePage::Progress, .. }))
		.on_click(move |_, window, cx| toggle_frame.update(cx, |frame, cx| frame.toggle_file_tree(window, cx)));
	Some(key.into_any_element())
}

/// The right column's toggle (`ctl:head:right-col`, `⌥⌘B`), on a workspace with a right column
/// (`>= TWO_COL_AT`). It is never lit; its column shows whether it is open. While `shown` glides
/// between 0 and 1 across `TWO_COL_AT`, it is drawn clipped and non-interactive so the words beside
/// it travel smoothly instead of jumping.
pub(super) fn right_column_toggle(parts: &FrameParts, shown: f32, cx: &App) -> Option<AnyElement> {
	if shown <= 0. {
		return None;
	}
	if parts.has_right_column && shown >= 1. {
		let toggle_frame = parts.frame.clone();
		let key = bar_tile::icon("head", "right-col", IconName::PanelRight, "Panels", cx)
			.aria_expanded(parts.right_col_open)
			.on_click(move |_, window, cx| toggle_frame.update(cx, |frame, cx| frame.toggle_right_column(window, cx)));
		return Some(key.into_any_element());
	}
	let tokens = &cx.look().tokens;
	let tile_h = tokens.size.bar_tile_h();
	let tile = bar_tile::still(cx)
		.w(tile_h)
		.px(px(0.))
		.justify_center()
		.child(gpui_kit::component::Icon::new(IconName::PanelRight).size(px(bar_tile::ICON)).text_color(tokens.bar.ink));
	let shown = shown.clamp(0., 1.);
	Some(
		crate::kit::clipping(div(), "bar-right-col")
			.flex_none()
			.ml(px(-bar_tile::GAP * (1. - shown)))
			.w(px(f32::from(tile_h) * shown))
			.opacity(shown)
			.child(tile)
			.into_any_element(),
	)
}

/// Graph with its key cap, as a tile; on the Graph page it goes back to the space. The cap shows in
/// the wide look, `wide` how far it has come in.
fn graph_word(frame: &Entity<Frame>, space_id: &SharedString, (on_graph, wide): (bool, f32), window: &mut Window, cx: &App) -> Key {
	let ink = cx.look().tokens.bar.ink;
	let hint = (wide > 0.).then(|| keys::bar_keycap("jump-graph", ink, "head", "graph-key")).flatten().map(|cap| if wide >= 1. { cap } else { bar_tile::sharing(cap, "graph-key", keys::bar_keycap_width("jump-graph", window, cx), wide) });
	let (tip, page) = if on_graph { ("Back to space", SpacePage::Progress) } else { ("Graph", SpacePage::Graph) };
	bar_tile::words("head", "space-graph", "Graph", cx).tip(tip).children(hint).on_click(go_to(frame, Place::Space { id: space_id.clone(), page }, window))
}

fn space_progress_bar_actions(parts: &FrameParts, space_id: &SharedString, wide: f32, window: &mut Window, cx: &App) -> AnyElement {
	let add_folder = (!parts.space_has_files).then(|| {
		let link_frame = parts.frame.clone();
		let link_id = space_id.clone();
		bar_tile::words("head", "add-folder", "Add a folder", cx).on_click(move |_, _, cx| link_frame.update(cx, |frame, cx| frame.link_folder_to_space(link_id.clone(), cx)))
	});
	let graph = graph_word(&parts.frame, space_id, (false, wide), window, cx);
	h_flex().flex_none().items_center().gap(px(bar_tile::GAP)).children(add_folder).child(graph).into_any_element()
}

fn space_graph_bar_actions(
	parts: &FrameParts,
	space_id: &SharedString,
	page_words: Option<(AnyElement, bool)>,
	wide: f32,
	window: &mut Window,
	cx: &App,
) -> AnyElement {
	let (find_el, finding) = match page_words {
		Some((words, finding)) => (Some(words), finding),
		None => (None, false),
	};
	let graph_word = (!finding).then(|| graph_word(&parts.frame, space_id, (true, wide), window, cx));
	h_flex().flex_none().items_center().gap(px(bar_tile::GAP)).children(graph_word).children(find_el).into_any_element()
}

pub(super) fn zoom_word(parts: &FrameParts, window: &mut Window, cx: &mut App) -> Option<AnyElement> {
	let text_zoomed = (parts.text_size - 1.).abs() > 0.01;
	let pinch_zoomed = parts.magnifier.zoom > 1. + 0.001;
	if !text_zoomed && !pinch_zoomed {
		return None;
	}
	let label = magnifier::zoom_label(parts.magnifier.zoom * parts.text_size);
	let op = fade_on_change("zoom", "on".into(), window, cx);
	let ink = cx.look().tokens.bar.ink;
	Some(
		bar_tile::tile("head", "zoom", cx)
			.opacity(op)
			.tip("Back to 100%")
			.child(Words::new(label, Role::Count, ink).fixed().named("head", "zoom"))
			.on_click(act(&parts.frame, window, Frame::reset_text_size))
			.into_any_element(),
	)
}

/// Noise while it plays: a press stops it.
pub(super) fn noise_word(parts: &FrameParts, window: &Window, cx: &App) -> Option<AnyElement> {
	if !parts.sounds_on || !parts.noise_playing {
		return None;
	}
	let key = bar_tile::words("nav", "noise", "Noise", cx).tip("Stop brown noise").on_click(act(&parts.frame, window, Frame::toggle_noise));
	Some(key.into_any_element())
}

/// The magnifier: Search's key, and its sheet under it while open.
pub(super) fn search_key(parts: &FrameParts, window: &mut Window, cx: &mut App) -> AnyElement {
	let frame = parts.frame.clone();
	let on_pick: search::OnPick = Rc::new(move |chat_id, _, cx| frame.update(cx, |frame, cx| frame.open_saved_chat(chat_id, cx)));
	search::key((&parts.frame, &parts.feed, parts.now_ms), on_pick, window, cx)
}

pub(super) fn teacher_key(parts: &FrameParts, width: f32, window: &mut Window, cx: &mut App) -> AnyElement {
	teacher_sheet::key(&parts.frame, (&parts.teacher, &parts.doing), parts.teacher_sheet.clone(), width, window, cx)
}

pub(super) fn app_menu(parts: &FrameParts, window: &mut Window, cx: &mut App) -> AnyElement {
	let trigger = bar_tile::words("nav", "app", "Menu", cx);
	let (frame, feed, noise) = (parts.frame.clone(), parts.feed.clone(), parts.sounds_on.then_some(parts.noise_playing));
	// Its rows are built only while it shows, so a closed Menu reads no chat on a draw.
	menu::hanging_lazy("app-menu", trigger, Anchor::TopRight, move |cx| app_menu_items(&frame, &feed, noise, cx), window, cx)
}

/// The Menu's rows; `noise` is whether Noise plays, while sounds are on.
fn app_menu_items(frame: &Entity<Frame>, feed: &Entity<Feed>, noise: Option<bool>, cx: &App) -> Vec<MenuItem> {
	let mut items: Vec<MenuItem> = APP_MENU
		.into_iter()
		.map(|(name, id)| {
			let thing = menu::slug(name);
			let fired = id.and_then(keymap::action).and_then(|action| action.fired());
			let frame = frame.clone();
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
	// The chats from before every chat had a space, while there are any, after the rows every
	// learner has, so those keep their places.
	if feed.read(cx).data().has_unsorted_chats() {
		items.push(MenuItem {
			id: "unsorted-chats".into(),
			square: None,
			label: search::UNSORTED_CHATS.into(),
			end: None,
			danger: false,
			on_pick: Rc::new(|window, cx| search::open_unsorted("menu", window, cx)),
		});
	}
	if let Some(playing) = noise {
		let frame = frame.clone();
		let status = if playing { "On" } else { "Off" };
		// After Keyboard shortcuts.
		let after_shortcuts = items.iter().position(|item| item.id.as_ref() == "keyboard-shortcuts").map_or(items.len(), |at| at + 1);
		items.insert(
			after_shortcuts,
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
	items
}

/// The Graph page's words: Find while it has facts, and with no space Add files,
/// which gives way while Find is open.
fn graph_bar_words(graph: &Entity<GraphPage>, wide: f32, cx: &App) -> Option<(AnyElement, bool)> {
	let page = graph.read(cx);
	let has_facts = page.data.ready().is_some_and(|data| !data.facts.is_empty());
	let (finding, field) = (page.find_open, page.find_input.clone());
	let import = (page.scope.is_none() && !finding).then(|| {
		let key = bar_tile::words("graph", "import-notes", if page.importing { "Adding…" } else { "Add files" }, cx);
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
				wide,
			},
			cx,
		)
	});
	(find.is_some() || import.is_some()).then(|| (h_flex().flex_none().items_center().gap(px(bar_tile::GAP)).children(find).children(import).into_any_element(), finding))
}
