//! The lists of a space's sidebar, built from the space's model: what each key in them does, and
//! the rows of the space it replaces on a tab switch while they leave.

use std::rc::Rc;
use std::time::Instant;

use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Entity, Pixels, SharedString, Window, div, px};

use crate::kit::one_window::chats_rail::{clear_find, toggle_all_chats};
use crate::kit::one_window::files_column::{self, SidebarListsSpec, SpaceRows};
use crate::look::compose::SidebarParts;
use crate::motion::scroll::Glide;
use crate::motion::seconds_since;
use crate::motion::words::{Layer, Pace, WordsChange};
use crate::pages::progress::ProgressModel;

/// A space's rows as the sidebar drew them: its lists, the chat open beside them and the file the
/// teacher reads in it.
#[derive(Clone)]
struct Drawn {
	model: Rc<ProgressModel>,
	chat: Option<SharedString>,
	reading_file: Option<SharedString>,
}

/// The sidebar's rows on their way from one space's to another's: the tab of the space shown, the
/// change, which slides as the page's words do, the lists' glide to their top with it, how far down
/// the lists were as it began, and the space, and its tab, whose lists showed nothing last, as it
/// was not read.
struct Rows {
	epoch: Instant,
	shown: Option<(usize, WordsChange<Drawn>)>,
	to_top: Glide,
	/// How far down the lists were held as the switch began, grown by a scroll down on the way.
	scrolled: Pixels,
	/// How far down the lists were at the last draw.
	seen: Pixels,
	blank: Option<(SharedString, usize)>,
}

fn rows_state(window: &mut Window, cx: &mut App) -> Entity<Rows> {
	window.use_keyed_state("sidebar:rows", cx, |_, cx| Rows { epoch: cx.background_executor().now(), shown: None, to_top: Glide::default(), scrolled: px(0.), seen: px(0.), blank: None })
}

/// The rows drawn this frame: the space shown, last, and the spaces it replaces while they leave,
/// and how far down the lists must still reach to hold their place on the way. A sidebar that was not
/// drawn last frame starts at rest. Lists scrolled down as a switch begins glide to their top with
/// it, as the new rows come in, so the heads never jump.
fn layers(sidebar: &SidebarParts, window: &mut Window, cx: &mut App) -> (Vec<Layer<Drawn>>, Pixels) {
	let drawn = Drawn { model: sidebar.model.clone(), chat: sidebar.chat.clone(), reading_file: sidebar.reading_file.clone() };
	let tab = sidebar.model.tab;
	let scroll = &sidebar.model.files_scroll;
	let rows = rows_state(window, cx);
	let (layers, moving, held, to_top) = rows.update(cx, |rows, cx| {
		let now = seconds_since(rows.epoch, cx);
		let way = |from: usize| if tab >= from { 1. } else { -1. };
		// The tab of lists that showed nothing, their space not read, that a switch left.
		let left_blank = rows.blank.take().filter(|(was, _)| *was != drawn.model.space.id).map(|(_, from)| from);
		match (&mut rows.shown, left_blank) {
			(Some((_, change)), _) if change.words().model.space.id == drawn.model.space.id => change.renew(drawn),
			(Some((at, change)), _) => {
				let space = drawn.model.space.id.clone();
				change.go(drawn, way(*at), (cx.reduce_motion(), Pace::Zen), now, move |left| left.model.space.id == space);
				*at = tab;
				rows.scrolled = -scroll.offset().y;
				rows.to_top.to(px(0.));
			}
			// A sidebar that opens holds its rows.
			(None, Some(from)) => rows.shown = Some((tab, WordsChange::coming(drawn, way(from), (cx.reduce_motion(), Pace::Zen), now))),
			(None, None) => rows.shown = Some((tab, WordsChange::settled(drawn))),
		}
		let (layers, moving, along) = rows.shown.as_ref().map_or((Vec::new(), false, 1.), |(_, change)| (change.layers(now), change.moving(now), change.along(now) as f32));
		// A scroll down by the learner on the way holds the lists where it left them, and lets them
		// go with the rest of the slide.
		let at = -scroll.offset().y;
		if moving && along < 1. && at > rows.seen + px(0.5) {
			rows.scrolled = rows.scrolled.max(at / (1. - along));
		}
		rows.seen = at;
		let held = rows.scrolled * (1. - along);
		if !moving {
			rows.scrolled = px(0.);
		}
		(layers, moving, held, rows.to_top.clone())
	});
	if moving {
		window.request_animation_frame();
	}
	to_top.drive(scroll, window, cx);
	// The lists stay as tall as where they were when the switch began, or where the learner took
	// them on the way, less as its slide goes on, so they are never cut short at once. While the glide
	// holds the view, a point more than its place, so the lists' height rounded in layout never
	// clamps it, which the glide would take for the learner's own scroll.
	let gliding = if to_top.gliding() { px(1.) - scroll.offset().y } else { px(0.) };
	(layers, held.max(gliding))
}

/// The sidebar's lists for its space: Find, the chats, the files and what was
/// made. Nothing while the space's lists are not read; the page says so.
pub(crate) fn sidebar_lists(sidebar: &SidebarParts, window: &mut Window, cx: &mut App) -> AnyElement {
	let model = &sidebar.model;
	if model.shown.ready().is_none() {
		rows_state(window, cx).update(cx, |rows, _| (rows.shown, rows.blank) = (None, Some((model.space.id.clone(), model.tab))));
		return div().into_any_element();
	}
	model.page.update(cx, |page, cx| page.flush_pending_find_clear(window, cx));
	let (layers, down) = layers(sidebar, window, cx);
	let rows = layers
		.iter()
		.filter_map(|layer| {
			let Drawn { model, chat, reading_file } = &layer.words;
			let shown = model.shown.ready()?;
			let words = SpaceRows {
				space: &model.space.id,
				space_color: model.space.color_index,
				active_chat_id: chat.as_ref(),
				chats: &shown.left_chats,
				total_chats: shown.total_space_chats,
				chats_expanded: model.earlier_expanded,
				files_view: &shown.left_files,
				selected_file_id: model.open_right_file.as_ref().map(|file| file.file_id.as_ref()),
				reading_file_id: reading_file.as_ref(),
				collapsed: &model.files_collapsed,
				made: &shown.made,
			};
			Some(Layer { words, opacity: layer.opacity, shift: layer.shift, change: layer.change })
		})
		.collect();
	let space = model.space.id.clone();

	let (frame, id) = (model.frame.clone(), space.clone());
	let on_new_chat = Rc::new(move |window: &mut Window, cx: &mut App| frame.update(cx, |frame, cx| frame.go_new_chat(id.clone(), true, window, cx)));
	let page = model.page.clone();
	let on_clear_find = Rc::new(move |window: &mut Window, cx: &mut App| {
		page.update(cx, |page, cx| {
			clear_find(&mut page.find_query, &page.find, window, cx);
			cx.notify();
		});
	});
	let (frame, id) = (model.frame.clone(), space.clone());
	let on_open_chat = Rc::new(move |chat_id: SharedString, window: &mut Window, cx: &mut App| frame.update(cx, |frame, cx| frame.open_sidebar_chat(id.clone(), chat_id, window, cx)));
	let (frame, id) = (model.frame.clone(), space.clone());
	let on_add_files = Rc::new(move |_: &mut Window, cx: &mut App| frame.update(cx, |frame, cx| frame.add_files_to_space(id.clone(), cx)));
	let (frame, id) = (model.frame.clone(), space.clone());
	let on_drop_paths = Rc::new(move |paths, cx: &mut App| frame.update(cx, |frame, cx| frame.drop_paths_into_space(id.clone(), paths, cx)));
	let page = model.page.clone();
	let on_toggle_group = Rc::new(move |key: SharedString, _: &mut Window, cx: &mut App| page.update(cx, |page, cx| page.toggle_file_group(key, cx)));
	let (frame, id) = (model.frame.clone(), space);
	let on_open_file = Rc::new(move |file_id: SharedString, window: &mut Window, cx: &mut App| {
		frame.update(cx, |frame, cx| frame.open_sidebar_file(id.clone(), file_id, window, cx));
	});

	files_column::sidebar_lists(
		SidebarListsSpec {
			rows,
			down,
			find_input: &model.find_input,
			find_query: &model.find_query,
			file_tools: &sidebar.file_tools,
			scroll: &model.files_scroll,
			over_page: sidebar.slide().covers_page(),
			frame: &model.frame,
			on_new_chat,
			on_clear_find,
			on_open_chat,
			on_toggle_all_chats: toggle_all_chats(&model.page, |page| &mut page.earlier),
			on_add_files,
			on_drop_paths,
			on_toggle_group,
			on_open_file,
		},
		window,
		cx,
	)
}
