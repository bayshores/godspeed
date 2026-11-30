//! Each place's head and page, composed for its room from its model, which is kept between frames
//! and built again only once what it reads changed. A place not built yet has the not-built page
//! under its head.

use std::rc::Rc;

use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, ElementId, Entity, SharedString, Window, container_query, div};

use super::Frame;
use crate::derive::home::date_words;
use crate::derive::lesson_dock::{DOCK_MIN_W, DOCK_WIDTH_KEY};
use crate::kit::files_tab::model::SPLIT_WIDTH_KEY;
use crate::kit::not_built;
use crate::look::compose::{DeadlineHead, Head, Room};
use crate::look::quiet::{DeadlineDetailModel, DeadlinesModel, FilesModel, PluginTabModel, SettingsModel};
use crate::look::{ActiveLook as _, quiet};
use crate::pages::ask::AskModel;
use crate::pages::cheat_sheet::CheatSheetModel;
use crate::pages::graph::GraphModel;
use crate::pages::home::{HomeModel, studied_of};
use crate::pages::lesson::LessonModel;
use crate::pages::progress::ProgressModel;
use crate::pages::study::StudyModel;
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
				Some(space) => {
					let plugins = self.bar.as_ref().map(|b| b.read(cx).space_plugins().to_vec()).unwrap_or_default();
					Head::Space { space: space.clone(), page: Some(*page), active_plugin: None, plugins }
				}
				// The spaces are being read.
				None => Head::Named { title: page.name().into() },
			},
			Place::Plugin { space: id, plugin } => match spaces.iter().find(|space| &space.id == id) {
				Some(space) => {
					let plugins = self.bar.as_ref().map(|b| b.read(cx).space_plugins().to_vec()).unwrap_or_default();
					Head::Space { space: space.clone(), page: None, active_plugin: Some(plugin.clone()), plugins }
				}
				None => Head::Named { title: plugin.clone() },
			},
			Place::SavedLesson(_) => {
				let space_id = self.lesson.read(cx).space().or(self.lesson_space_hint.as_ref());
				Head::Lesson { space: spaces.iter().find(|open| Some(&open.id) == space_id).cloned(), lesson: self.lesson.clone(), plugins: self.bar.clone() }
			}
			Place::NoSpace(SpacePage::Progress) => Head::Named { title: "Lessons with no space".into() },
			Place::Mock { space, .. } => {
				Head::Mock { space: spaces.iter().find(|open| &open.id == space).cloned(), mock: self.mock.clone() }
			}
			Place::Deadline(id) => match self.deadline_detail.read(cx).detail() {
				Some(detail) => Head::Deadline(DeadlineHead {
					space: spaces.iter().find(|open| open.id == detail.space_id).cloned(),
					title: detail.deadline.name.clone(),
					is_interview: detail.deadline.kind.as_ref() == "interview",
					deadline_id: id.clone(),
					detail: self.deadline_detail.clone(),
				}),
				None => Head::Named { title: "Deadline".into() },
			},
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
				let extra = (self.lesson_start.version, self.corner.version);
				let start_state = &self.lesson_start;
				let overdue = (&self.corner.overdue_ticked, self.corner.overdue_busy, self.corner.overdue_error.as_ref());
				let model = self.models.home.of((changes.feed, changes.home, now, last.clone(), extra), || {
					HomeModel::new(feed, now, entities, last.as_ref(), start_state, overdue, cx)
				});
				container_query(move |size, window, cx| quiet::home(&model, Room::of(size), window, cx)).into_any_element()
			}
			Place::Study => {
				let (frame_ref, study) = (frame.clone(), self.study.clone());
				let space = study.read(cx).space.clone();
				let start_ver = self.lesson_start.version;
				let model = self.models.study.of((changes.feed, changes.study, now, start_ver, space), || StudyModel::new(feed, now, frame_ref, study, cx));
				container_query(move |size, window, cx| quiet::study(&model, Room::of(size), window, cx)).into_any_element()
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
			Place::Mock { .. } => {
				let (mock, frame_ref) = (self.mock.clone(), frame.clone());
				container_query(move |size, window, cx| quiet::mock(&mock, &frame_ref, Room::of(size), window, cx)).into_any_element()
			}
			Place::Space { id, page: SpacePage::Progress } => {
				let entities = (frame.clone(), self.progress.clone());
				let folds = &self.view_state.state().folds;
				let model = self.models.progress.of((changes.feed, changes.progress, now, Some(id.clone())), || ProgressModel::new(feed, Some(id), now, entities, folds, cx));
				// Every state the look keeps for the page belongs to this space, so another space's
				// page starts afresh.
				let space = ElementId::Name(format!("space:{id}").into());
				container_query(move |size, window, cx| window.with_element_namespace(space.clone(), |window| quiet::progress(&model, Room::of(size), window, cx))).into_any_element()
			}
			Place::NoSpace(SpacePage::Progress) => {
				let entities = (frame.clone(), self.progress.clone());
				let folds = &self.view_state.state().folds;
				let model = self.models.progress.of((changes.feed, changes.progress, now, None), || ProgressModel::new(feed, None, now, entities, folds, cx));
				container_query(move |size, window, cx| window.with_element_namespace("space:no-space", |window| quiet::progress(&model, Room::of(size), window, cx))).into_any_element()
			}
			Place::Space { id, page: SpacePage::Files } => self.files_page(Some(id), frame, cx),
			Place::NoSpace(SpacePage::Files) => self.files_page(None, frame, cx),
			Place::Space { id, page: SpacePage::Deadlines } => self.deadlines_page(Some(id), frame, cx),
			Place::NoSpace(SpacePage::Deadlines) => self.deadlines_page(None, frame, cx),
			Place::Deadline(id) => self.deadline_detail_page(id, frame, cx),
			Place::Space { id, page: SpacePage::Graph } => self.graph_page(Some(id), frame, cx),
			Place::NoSpace(SpacePage::Graph) => self.graph_page(None, frame, cx),
			Place::CheatSheet(deadline_id) => {
				let sheet = self.cheat_sheet.clone();
				let model = self.models.cheat_sheet.of((changes.feed, changes.cheat_sheet, deadline_id.clone()), || CheatSheetModel::new(feed, sheet, cx));
				container_query(move |size, window, cx| quiet::cheat_sheet(&model, Room::of(size), window, cx)).into_any_element()
			}
			Place::Settings => {
				let text_size = self.view_state.state().text_size;
				let size_key = (text_size * 100.0).round() as i32;
				let (frame_ref, page_ref, update_snapshot) = (frame.clone(), self.settings.clone(), self.update_snapshot());
				let model = self.models.settings.of((changes.settings, size_key), || SettingsModel { frame: frame_ref, page: page_ref, text_size, update_snapshot });
				container_query(move |size, window, cx| quiet::settings(&model, Room::of(size), window, cx)).into_any_element()
			}
			Place::Plugin { space, plugin } => {
				let space_name = feed
					.data()
					.spaces
					.ready()
					.and_then(|spaces| spaces.iter().find(|s| &s.id == space))
					.map(|s| s.name.clone())
					.unwrap_or_default();
				let model = Rc::new(PluginTabModel {
					frame: frame.clone(),
					bar: self.bar.clone(),
					space_id: space.clone(),
					space_name,
					plugin_id: plugin.clone(),
				});
				container_query(move |size, _, cx| quiet::plugin_tab(&model, Room::of(size), cx)).into_any_element()
			}
			Place::Gone(_) => not_built::gone(frame),
			_ => not_built::page(),
		}
	}

	fn files_page(&mut self, id: Option<&SharedString>, frame: &Entity<Frame>, cx: &App) -> AnyElement {
		let (feed, changes, now) = (self.feed.read(cx), self.changes, self.now);
		let color_index = id.and_then(|id| feed.data().spaces.ready()?.iter().find(|s| &s.id == id)).map_or(0, |s| s.color_index);
		let teacher = feed.data().teacher_name();
		let split_width = id.and_then(|_| self.view_state.state().pane_width(SPLIT_WIDTH_KEY, 240., 520.));
		let split_key = split_width.map(|w| w.round() as i32);
		let (frame_ref, page_ref, space_id) = (frame.clone(), self.files.clone(), id.cloned());
		let model = self.models.files.of((changes.feed, changes.files, now, space_id.clone(), split_key), || FilesModel {
			frame: frame_ref,
			page: page_ref,
			space_id,
			color_index,
			teacher,
			now_ms: now,
			split_width,
		});
		if let Some(id) = id {
			let ns = ElementId::Name(format!("space-files:{id}").into());
			container_query(move |size, window, cx| window.with_element_namespace(ns.clone(), |window| quiet::files(&model, Room::of(size), window, cx))).into_any_element()
		} else {
			container_query(move |size, window, cx| quiet::files(&model, Room::of(size), window, cx)).into_any_element()
		}
	}

	fn graph_page(&mut self, id: Option<&SharedString>, frame: &Entity<Frame>, cx: &App) -> AnyElement {
		let (feed, changes) = (self.feed.read(cx), self.changes);
		let (frame_ref, graph) = (frame.clone(), self.graph.clone());
		let model = self.models.graph.of((changes.feed, changes.graph, id.cloned()), || GraphModel::new(feed, frame_ref, graph, cx));
		container_query(move |size, window, cx| quiet::graph(&model, Room::of(size), window, cx)).into_any_element()
	}

	fn deadlines_page(&mut self, id: Option<&SharedString>, frame: &Entity<Frame>, cx: &App) -> AnyElement {
		let (feed, changes, now) = (self.feed.read(cx), self.changes, self.now);
		let teacher = feed.data().teacher_name();
		let space_info = id.and_then(|id| feed.data().spaces.ready()?.iter().find(|s| &s.id == id));
		let color_index = space_info.map_or(0, |s| s.color_index);
		let space_name = space_info.map(|s| s.name.clone()).unwrap_or_default();
		let (frame_ref, page_ref, space_id) = (frame.clone(), self.deadlines.clone(), id.cloned());
		let model = self.models.deadlines.of((changes.feed, changes.deadlines, now, space_id.clone()), || DeadlinesModel {
			frame: frame_ref,
			page: page_ref,
			space_id,
			space_name,
			color_index,
			teacher,
			now_ms: now,
		});
		if let Some(id) = id {
			let ns = ElementId::Name(format!("space-deadlines:{id}").into());
			container_query(move |size, window, cx| window.with_element_namespace(ns.clone(), |window| quiet::deadlines(&model, Room::of(size), window, cx))).into_any_element()
		} else {
			container_query(move |size, window, cx| quiet::deadlines(&model, Room::of(size), window, cx)).into_any_element()
		}
	}

	fn deadline_detail_page(&mut self, id: &SharedString, frame: &Entity<Frame>, cx: &App) -> AnyElement {
		let (feed, changes, now) = (self.feed.read(cx), self.changes, self.now);
		let teacher = feed.data().teacher_name();
		let color_index = self
			.deadline_detail
			.read(cx)
			.detail()
			.and_then(|d| feed.data().spaces.ready()?.iter().find(|s| s.id == d.space_id))
			.map_or(0, |s| s.color_index);
		let (frame_ref, page_ref) = (frame.clone(), self.deadline_detail.clone());
		let model = self.models.deadline_detail.of((changes.feed, changes.deadline_detail, now, id.clone()), || DeadlineDetailModel {
			frame: frame_ref,
			page: page_ref,
			color_index,
			teacher,
			now_ms: now,
		});
		let ns = ElementId::Name(format!("deadline-detail:{id}").into());
		container_query(move |size, window, cx| window.with_element_namespace(ns.clone(), |window| quiet::deadline_detail(&model, Room::of(size), window, cx))).into_any_element()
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
	pub(super) study: u64,
	pub(super) lesson: u64,
	pub(super) ask: u64,
	pub(super) files: u64,
	pub(super) deadlines: u64,
	pub(super) deadline_detail: u64,
	pub(super) cheat_sheet: u64,
	pub(super) graph: u64,
	pub(super) settings: u64,
}

type HomeKey = (u64, u64, i64, Option<SharedString>, (u64, u64));
type LessonKey = (u64, u64, Option<SharedString>, bool, Option<i32>);
type AskKey = (u64, u64, i64, Option<SharedString>, Option<SharedString>);
type FilesKey = (u64, u64, i64, Option<SharedString>, Option<i32>);
type DeadlinesKey = (u64, u64, i64, Option<SharedString>);
type DeadlineDetailKey = (u64, u64, i64, SharedString);
type CheatSheetKey = (u64, u64, SharedString);
type GraphKey = (u64, u64, Option<SharedString>);

/// The pages' models, each kept with what it was built from: the changes counted, the time and
/// the frame's own state it reads.
#[derive(Default)]
pub(super) struct Models {
	home: Kept<HomeKey, HomeModel>,
	progress: Kept<(u64, u64, i64, Option<SharedString>), ProgressModel>,
	study: Kept<(u64, u64, i64, u64, Option<SharedString>), StudyModel>,
	lesson: Kept<LessonKey, LessonModel>,
	ask: Kept<AskKey, AskModel>,
	files: Kept<FilesKey, FilesModel>,
	deadlines: Kept<DeadlinesKey, DeadlinesModel>,
	deadline_detail: Kept<DeadlineDetailKey, DeadlineDetailModel>,
	cheat_sheet: Kept<CheatSheetKey, CheatSheetModel>,
	graph: Kept<GraphKey, GraphModel>,
	settings: Kept<(u64, i32), SettingsModel>,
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
