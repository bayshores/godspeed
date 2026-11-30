//! Each place's head and page, composed for its room from its model, which is kept between frames
//! and built again only once what it reads changed. A place not built yet has the not-built page
//! under its head.

use std::rc::Rc;

use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, ElementId, Entity, SharedString, Window, container_query, div};

use super::Frame;
use crate::derive::home::date_words;
use crate::derive::lesson_dock::{DOCK_MIN_W, DOCK_WIDTH_KEY};
use crate::kit::not_built;
use crate::look::compose::{Head, Room};
use crate::look::{ActiveLook as _, quiet};
use crate::pages::ask::AskModel;
use crate::pages::cheat_sheet::CheatSheetModel;
use crate::pages::graph::GraphModel;
use crate::pages::home::{HomeModel, studied_of};
use crate::pages::lesson::LessonModel;
use crate::pages::progress::ProgressModel;
use crate::pages::{Place, SpacePage};
use crate::records::spaces::Space;

impl Frame {
	pub(super) fn head(&self, spaces: &[Space], cx: &App) -> Head {
		match self.place.shown() {
			Place::Home => {
				let open: Vec<&Space> = spaces.iter().collect();
				Head::Home { long: date_words(self.now, false).into(), short: date_words(self.now, true).into(), studied: studied_of(self.feed.read(cx).data(), &open, self.now) }
			}
			Place::Space { id, page } => match spaces.iter().find(|space| &space.id == id) {
				Some(space) => Head::Space { space: space.clone(), page: *page },
				// The spaces are being read.
				None => Head::Named { title: page.name().into() },
			},
			Place::SavedLesson(_) => {
				let space_id = self.lesson.read(cx).space().or(self.lesson_space_hint.as_ref());
				Head::Lesson { space: spaces.iter().find(|open| Some(&open.id) == space_id).cloned(), lesson: self.lesson.clone(), plugins: self.bar.clone() }
			}
			Place::CheatSheet(_) => {
				let (deadline_id, deadline_name, can_export, printing) = self.cheat_sheet.read(cx).head_info();
				Head::CheatSheet { deadline_id, deadline_name, can_export, printing, page: self.cheat_sheet.clone() }
			}
			other => Head::Named { title: other.name() },
		}
	}

	/// The page of `place`, composed for its room, from its model as kept or built anew.
	fn page(&mut self, place: &Place, frame: &Entity<Frame>, cx: &App) -> AnyElement {
		let (feed, changes, now) = (self.feed.read(cx), self.changes, self.now);
		match place {
			Place::Home => {
				let entities = (frame.clone(), self.home.clone());
				let last = self.last_space.clone();
				let model = self.models.home.of((changes.feed, changes.home, now, last.clone()), || HomeModel::new(feed, now, entities, last.as_ref(), cx));
				container_query(move |size, window, cx| quiet::home(&model, Room::of(size), window, cx)).into_any_element()
			}
			Place::Ask(chat_id) => {
				let (frame_ref, ask, last) = (frame.clone(), self.ask_page.clone(), self.last_space.clone());
				let model = self.models.ask.of((changes.feed, changes.ask, now, chat_id.clone(), last.clone()), || {
					AskModel::new(feed, frame_ref, ask, last.as_ref(), now, cx)
				});
				container_query(move |size, window, cx| quiet::ask(&model, Room::of(size), window, cx)).into_any_element()
			}
			Place::SavedLesson(_) => {
				let (lesson, open) = (self.lesson.clone(), self.activity.is_open());
				let space = self.lesson.read(cx).space().or(self.lesson_space_hint.as_ref()).cloned();
				let dock_width = self.view_state.state().pane_width(DOCK_WIDTH_KEY, DOCK_MIN_W, 1200.);
				let dock_key = dock_width.map(|w| w.round() as i32);
				let frame_ref = frame.clone();
				let model = self.models.lesson.of((changes.feed, changes.lesson, space.clone(), open, dock_key), || LessonModel::new(feed.data(), space.as_ref(), frame_ref, lesson, open, dock_width));
				container_query(move |size, window, cx| quiet::lesson(&model, Room::of(size), window, cx)).into_any_element()
			}
			Place::Space { id, page: SpacePage::Progress } => {
				let entities = (frame.clone(), self.progress.clone());
				let folds = &self.view_state.state().folds;
				let model = self.models.progress.of((changes.feed, changes.progress, now, id.clone()), || ProgressModel::new(feed, id, now, entities, folds, cx));
				// Every state the look keeps for the page belongs to this space, so another space's
				// page starts afresh.
				let space = ElementId::Name(format!("space:{id}").into());
				container_query(move |size, window, cx| window.with_element_namespace(space.clone(), |window| quiet::progress(&model, Room::of(size), window, cx))).into_any_element()
			}
			Place::Space { id, page: SpacePage::Graph } => {
				let (frame_ref, graph) = (frame.clone(), self.graph.clone());
				let model = self.models.graph.of((changes.feed, changes.graph, Some(id.clone())), || GraphModel::new(feed, frame_ref, graph, cx));
				container_query(move |size, window, cx| quiet::graph(&model, Room::of(size), window, cx)).into_any_element()
			}
			Place::NoSpace(SpacePage::Graph) => {
				let (frame_ref, graph) = (frame.clone(), self.graph.clone());
				let model = self.models.graph.of((changes.feed, changes.graph, None), || GraphModel::new(feed, frame_ref, graph, cx));
				container_query(move |size, window, cx| quiet::graph(&model, Room::of(size), window, cx)).into_any_element()
			}
			Place::CheatSheet(deadline_id) => {
				let sheet = self.cheat_sheet.clone();
				let model = self.models.cheat_sheet.of((changes.feed, changes.cheat_sheet, deadline_id.clone()), || CheatSheetModel::new(feed, sheet, cx));
				container_query(move |size, window, cx| quiet::cheat_sheet(&model, Room::of(size), window, cx)).into_any_element()
			}
			Place::Gone(_) => not_built::gone(frame),
			_ => not_built::page(),
		}
	}

	/// The page area: the page left fading out, then the new one fading in as it rises. With it,
	/// the place whose page it draws now.
	pub(super) fn page_area(&mut self, frame: &Entity<Frame>, window: &mut Window, cx: &App) -> (AnyElement, Place) {
		let drawn = self.place.drawn(cx.look().moves.page, window, cx);
		let area = div().size_full().relative().left(drawn.off.0).top(drawn.off.1).opacity(drawn.opacity).child(self.page(&drawn.content, frame, cx)).into_any_element();
		(area, drawn.content)
	}
}

/// How many times the feed and the pages whose state a model reads have told of a change.
#[derive(Clone, Copy, Default)]
pub(super) struct Changes {
	pub(super) feed: u64,
	pub(super) home: u64,
	pub(super) progress: u64,
	pub(super) lesson: u64,
	pub(super) ask: u64,
	pub(super) cheat_sheet: u64,
	pub(super) graph: u64,
}

type LessonKey = (u64, u64, Option<SharedString>, bool, Option<i32>);
type AskKey = (u64, u64, i64, Option<SharedString>, Option<SharedString>);
type CheatSheetKey = (u64, u64, SharedString);
type GraphKey = (u64, u64, Option<SharedString>);

/// The pages' models, each kept with what it was built from: the changes counted, the time and
/// the frame's own state it reads.
#[derive(Default)]
pub(super) struct Models {
	home: Kept<(u64, u64, i64, Option<SharedString>), HomeModel>,
	progress: Kept<(u64, u64, i64, SharedString), ProgressModel>,
	lesson: Kept<LessonKey, LessonModel>,
	ask: Kept<AskKey, AskModel>,
	cheat_sheet: Kept<CheatSheetKey, CheatSheetModel>,
	graph: Kept<GraphKey, GraphModel>,
}

impl Models {
	/// Whether `group` was drawn open in the latest Progress model.
	pub(super) fn progress_group_open(&self, group: &str) -> Option<bool> {
		let shown = self.progress.0.as_ref()?.1.shown.ready()?;
		shown.lessons.groups.iter().find(|each| each.key.as_ref() == group).map(|each| each.open)
	}
}

/// A model kept between frames with what it was built from, and built again only once that
/// changed.
struct Kept<K, M>(Option<(K, Rc<M>)>);

impl<K, M> Default for Kept<K, M> {
	fn default() -> Self {
		Kept(None)
	}
}

impl<K: PartialEq, M> Kept<K, M> {
	fn of(&mut self, key: K, build: impl FnOnce() -> M) -> Rc<M> {
		if let Some((built, model)) = &self.0
			&& *built == key
		{
			return model.clone();
		}
		let model = Rc::new(build());
		self.0 = Some((key, model.clone()));
		model
	}
}
