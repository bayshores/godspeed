//! The top bar's menus (`+`, `Menu`, a space's `⋮`), the sidebar's key at its left, after the
//! window's buttons, and its keys at the right: the page's own actions, the zoom, and `Noise` while
//! it plays. Each is a bar tile, and none is lit: the open tab is the bar's one lit thing.

use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::base::Selectable;
use gpui_kit::prelude::*;
use gpui_kit::{Anchor, AnyElement, App, Entity, Hsla, SharedString, TestSupportExt as _, Window, div, px};

use super::super::lesson_head::lesson_bar_words;
use super::super::mock::mock_bar_words;
use super::housing::gutter_width;
use super::plugins::{BarPlugin, plugins_word};
use super::{BarWord, fade_on_change};
use crate::frame::{Frame, act, go_to};
use crate::kit::bar_tile::{self, INSIDE_GAP};
use crate::kit::keymap;
use crate::kit::keys::{self, Key, KeyKind};
use crate::kit::menu::{self, MenuEnd, MenuItem};
use crate::kit::pixel_icon::{PixelGlyph, PixelIcon};
use crate::kit::{popup, search, teacher_sheet};
use crate::kit::words::{Role, Words};
use crate::derive::space_dialog::REOPEN;
use crate::kit::{ctl, reg};
use crate::look::ActiveLook as _;
use crate::look::compose::{BarPage, FrameParts, Head};
use crate::look::tokens::BAR_MORE_W;
use crate::magnifier;
use crate::motion;
use crate::pages::graph::GraphPage;
use crate::pages::{Place, SpacePage};
use crate::records::feed::Feed;
use crate::records::plugins_runtime::ShownPlugin;
use crate::records::spaces::Space;

const APP_MENU: [(&str, Option<&str>); 5] = [
	("Settings", Some("open-settings")),
	("Keyboard shortcuts", Some("shortcuts")),
	("Release notes", None),
	("Report a bug", None),
	("Open godspeed folder", None),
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
			label: format!("Show in {}", crate::os::open::file_browser_name()).into(),
			end: None,
			danger: false,
			on_pick: Rc::new(move |_, cx| finder_frame.update(cx, |frame, cx| frame.show_space_in_finder(&finder_id, cx))),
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

/// The `+` tab (`ctl:nav:add-space`): makes a new space and goes to it.
pub(super) fn plus_tab(parts: &FrameParts, cx: &mut App) -> AnyElement {
	let frame = parts.frame.clone();
	bar_tile::icon("nav", "add-space", IconName::Plus, "Add a space", cx).on_click(move |_, _, cx| frame.update(cx, |frame, cx| frame.add_new_space(cx))).into_any_element()
}

/// The page's own words, with `wide` how far their room has traveled from the compact look's to the
/// wide look's.
pub(super) fn page_words(parts: &FrameParts, wide: f32, window: &mut Window, cx: &mut App) -> Vec<BarWord> {
	let page_words = match &parts.bar_page {
		Some(BarPage::Graph(graph)) => graph_bar_words(graph, window, cx),
		None => Vec::new(),
	};
	match &parts.head {
		Head::Space { space, page: Some(SpacePage::Progress), plugins, .. } => space_progress_bar_words(parts, &space.id, plugins, wide, window, cx),
		Head::Space { space, page: Some(SpacePage::Graph), .. } => {
			std::iter::once(graph_word(&parts.frame, &space.id, (true, wide), window, cx)).chain(page_words).collect()
		}
		Head::Space { space, plugins, active_plugin, .. } => {
			// The way from one plugin's page to another's; a lone plugin has no other.
			let others = (plugins.len() > 1).then(|| space_plugins_word(&parts.frame, &space.id, plugins, active_plugin.as_ref(), window, cx)).flatten();
			let (frame, id) = (parts.frame.clone(), space.id.clone());
			let edit = BarWord::new("head:edit-space", bar_tile::words_width("Edit space", window, cx), move |_, cx| {
				let (frame, id) = (frame.clone(), id.clone());
				bar_tile::words("head", "edit-space", "Edit space", cx).on_click(move |_, window, cx| frame.update(cx, |frame, cx| frame.open_edit_space(id.clone(), window, cx))).into_any_element()
			});
			page_words.into_iter().chain(others).chain([edit]).collect()
		}
		Head::Lesson { space, lesson, plugins } => {
			let graph = space.as_ref().map(|sp| graph_word(&parts.frame, &sp.id, (false, wide), window, cx));
			lesson_bar_words(lesson, plugins.as_ref(), graph, parts.has_right_column(window, cx), wide, window, cx)
		}
		Head::Mock { mock, .. } => mock_bar_words(mock, window, cx),
		Head::Deadline(info) => {
			let detail = info.detail.clone();
			vec![BarWord::new("head:edit-deadline", bar_tile::words_width("Edit deadline", window, cx), move |_, cx| {
				let detail = detail.clone();
				bar_tile::words("head", "edit-deadline", "Edit deadline", cx).on_click(move |_, window, cx| detail.update(cx, |d, cx| d.open_edit(window, cx))).into_any_element()
			})]
		}
		Head::Named => page_words,
		Head::NewSpace => Vec::new(),
	}
}

/// The sidebar's key (`ctl:head:sidebar`, `⌘B`), on every page of an open space, which the frame draws
/// over the bar: it follows the window's buttons on the bar's first line, open or shut, and never
/// moves. It is never lit: the sidebar shows whether it is open.
pub(in crate::look::quiet) fn sidebar_key(parts: &FrameParts, cx: &App) -> Option<AnyElement> {
	let sidebar = parts.sidebar.as_ref().filter(|sidebar| sidebar.here || sidebar.key_room > 0.001)?;
	let (row_h, tile) = {
		let size = &cx.look().tokens.size;
		(f32::from(size.bar_h), f32::from(size.bar_tile_h()))
	};
	let x = f32::from(gutter_width());
	let (frame, open) = (parts.frame.clone(), sidebar.open && !sidebar.peeking);
	let key = bar_tile::icon("head", "sidebar", IconName::PanelLeft, "Chats and files", cx)
		.aria_expanded(open)
		.on_click(move |_, window, cx| frame.update(cx, |frame, cx| frame.toggle_sidebar(window, cx)));
	let key = div().id(reg("sidebar:key")).absolute().left(px(x)).top(px((row_h - tile) / 2.)).opacity(sidebar.key_room).child(key).test_support();
	// A key on its way out of a page with no sidebar takes no press.
	Some(if sidebar.here { key.into_any_element() } else { motion::inert(div().child(key)).into_any_element() })
}

/// Graph with its key cap, as a tile; on the Graph page it goes back to the space. The cap shows in
/// the wide look, `wide` how far it has come in.
fn graph_word(frame: &Entity<Frame>, space_id: &SharedString, (on_graph, wide): (bool, f32), window: &Window, cx: &App) -> BarWord {
	let cap = keys::hint("jump-graph").map(|_| keys::bar_keycap_width("jump-graph", window, cx));
	let width = bar_tile::words_width("Graph", window, cx) + cap.map_or(0., |cap| (INSIDE_GAP + cap) * wide.clamp(0., 1.));
	let (frame, space_id) = (frame.clone(), space_id.clone());
	BarWord::new("head:space-graph", width, move |window, cx| {
		let ink = cx.look().tokens.bar.ink;
		let hint = (wide > 0.).then(|| keys::bar_keycap("jump-graph", ink, "head", "graph-key")).flatten().map(|cap| if wide >= 1. { cap } else { bar_tile::sharing(cap, "graph-key", keys::bar_keycap_width("jump-graph", window, cx), (wide, wide)) });
		let tip = if on_graph { "Back" } else { "Graph" };
		let key = bar_tile::words("head", "space-graph", "Graph", cx).tip(tip).aria_label(if on_graph { "Back from Graph" } else { "Graph" }).children(hint);
		if on_graph {
			key.on_click(act(&frame, window, Frame::close_graph)).into_any_element()
		} else {
			key.on_click(go_to(&frame, Place::Space { id: space_id.clone(), page: SpacePage::Graph }, window)).into_any_element()
		}
	})
}

fn space_progress_bar_words(parts: &FrameParts, space_id: &SharedString, plugins: &[ShownPlugin], wide: f32, window: &Window, cx: &App) -> Vec<BarWord> {
	let add_folder = parts.offer_folder.then(|| {
		let (frame, id) = (parts.frame.clone(), space_id.clone());
		BarWord::new("head:add-folder", bar_tile::words_width("Add a folder", window, cx), move |_, cx| {
			let (frame, id) = (frame.clone(), id.clone());
			bar_tile::words("head", "add-folder", "Add a folder", cx).on_click(move |_, _, cx| frame.update(cx, |frame, cx| frame.link_folder_to_space(id.clone(), cx))).into_any_element()
		})
	});
	let plugins = space_plugins_word(&parts.frame, space_id, plugins, None, window, cx);
	let graph = graph_word(&parts.frame, space_id, (false, wide), window, cx);
	add_folder.into_iter().chain(plugins).chain([graph]).collect()
}

/// The word of the plugins made for a space, `shown` the one whose page this is.
fn space_plugins_word(frame: &Entity<Frame>, space_id: &SharedString, plugins: &[ShownPlugin], shown: Option<&SharedString>, window: &Window, cx: &App) -> Option<BarWord> {
	let plugins = plugins
		.iter()
		.map(|plugin| {
			let (frame, place) = (frame.clone(), Place::Plugin { space: space_id.clone(), plugin: plugin.id.clone() });
			BarPlugin {
				id: plugin.id.clone(),
				label: plugin.label.clone(),
				open: (shown == Some(&plugin.id)).then_some(true),
				on_pick: Rc::new(move |_, cx| frame.update(cx, |frame, cx| frame.go(place.clone(), cx))),
			}
		})
		.collect();
	plugins_word("space-plugin", plugins, window, cx)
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
			.aria_label(format!("{label}, back to 100%"))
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
	let on_pick: search::OnPick = Rc::new(move |chat_id, window, cx| frame.update(cx, |frame, cx| frame.open_saved_chat(chat_id, window, cx)));
	search::key((&parts.frame, &parts.feed, parts.now_ms), on_pick, window, cx)
}

pub(super) fn teacher_key(parts: &FrameParts, width: f32, window: &mut Window, cx: &mut App) -> AnyElement {
	teacher_sheet::key(&parts.frame, (&parts.teacher, &parts.doing), parts.teacher_sheet.clone(), width, window, cx)
}

pub(super) fn app_menu(parts: &FrameParts, window: &mut Window, cx: &mut App) -> AnyElement {
	let trigger = bar_tile::words("nav", "app", "Menu", cx);
	let (frame, feed, noise) = (parts.frame.clone(), parts.feed.clone(), parts.sounds_on.then_some(parts.noise_playing));
	let closed = parts.closed_spaces.clone();
	// Its rows are built only while it shows, so a closed Menu reads no chat on a draw.
	menu::hanging_lazy("app-menu", trigger, Anchor::TopRight, move |cx| app_menu_items(&frame, &feed, &closed, noise, cx), window, cx)
}

/// The Menu's rows; `closed` are the closed spaces, `noise` is whether Noise plays, while sounds
/// are on.
fn app_menu_items(frame: &Entity<Frame>, feed: &Entity<Feed>, closed: &[Space], noise: Option<bool>, cx: &App) -> Vec<MenuItem> {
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
					} else if name == "Open godspeed folder" {
						frame.update(cx, |frame, cx| frame.open_godspeed_folder(cx));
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
	// Each closed space, to reopen and go to.
	for closed in closed {
		let (frame, id) = (frame.clone(), closed.id.clone());
		items.push(MenuItem {
			id: format!("reopen-{}", closed.id).into(),
			square: Some(closed.color_index),
			label: closed.name.clone(),
			end: Some(MenuEnd::Word(REOPEN.into())),
			danger: false,
			on_pick: Rc::new(move |_, cx| frame.update(cx, |frame, cx| frame.reopen_and_open_space(id.clone(), cx))),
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

/// The Graph page's top-bar words: only Add files on the Unsorted graph (Find lives in the foot).
/// While that graph is empty its page has the key, so the bar shows only an import that runs.
fn graph_bar_words(graph: &Entity<GraphPage>, window: &Window, cx: &App) -> Vec<BarWord> {
	let page = graph.read(cx);
	let on_page = page.data.ready().is_some_and(|data| data.is_empty()) && !page.importing;
	let import = (page.scope.is_none() && !on_page).then(|| {
		let label = if page.importing { "Adding…" } else { "Add files" };
		let (graph, importing) = (graph.clone(), page.importing);
		BarWord::new("graph:import-notes", bar_tile::words_width(label, window, cx), move |_, cx| {
			let key = bar_tile::words("graph", "import-notes", label, cx);
			let graph = graph.clone();
			if importing { key.disabled(true) } else { key.on_click(move |_, _, cx| graph.update(cx, GraphPage::pick_import_notes)) }.into_any_element()
		})
	});
	import.into_iter().collect()
}
