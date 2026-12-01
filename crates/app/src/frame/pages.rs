//! Each place's head and page, composed for its room from its model, which is kept between frames
//! and built again only once what it reads changed. A place not built yet has the not-built page
//! under its head.

use std::rc::Rc;

use gpui_kit::{AnyElement, App, ElementId, Entity, SharedString, Window};

use super::Frame;
use crate::derive::lesson_dock::{DOCK_MIN_W, DOCK_WIDTH_KEY};
use crate::kit::files_tab::model::SPLIT_WIDTH_KEY;
use crate::kit::not_built;
use crate::look::compose::{DeadlineHead, Head, TabCounts};
use crate::look::quiet::{self, DeadlineDetailModel, DeadlinesModel, FilesModel, PluginTabModel, SettingsModel};
use crate::motion::travel::PageRenderer;
use crate::pages::ask::AskModel;
use crate::pages::cheat_sheet::CheatSheetModel;
use crate::pages::graph::GraphModel;
use crate::pages::home::HomeModel;
use crate::pages::lesson::LessonModel;
use crate::pages::progress::ProgressModel;
use crate::pages::study::StudyModel;
use crate::pages::{Place, SpacePage};
use crate::records::Read;
use crate::records::spaces::Space;

impl Frame {
	/// The counts beside `space`'s tabs, from the feed: a fact counts as studied once a lesson made or
	/// touched it or it has an answer, and a deadline as coming up until it is due.
	fn tab_counts(&self, space: &Space, cx: &App) -> TabCounts {
		let data = self.feed.read(cx).data();
		let studied = data.progress.get(&space.id).and_then(Read::ready).filter(|progress| !progress.facts.is_empty()).map(|progress| {
			let studied = progress.facts.iter().filter(|fact| fact.in_lessons || fact.tally.answered > 0).count();
			(studied as f32 * 100. / progress.facts.len() as f32).round() as u32
		});
		let deadlines = data.deadlines.ready().map(|deadlines| deadlines.open.iter().filter(|d| d.space_id == space.id && d.due_ms.is_none_or(|due| due > self.now)).count());
		TabCounts { studied, files: Some(space.file_count), deadlines }
	}

	pub(super) fn head(&self, spaces: &[Space], cx: &App) -> Head {
		match self.place.shown() {
			Place::Home => Head::Home,
			Place::Space { id, page } => match spaces.iter().find(|space| &space.id == id) {
				Some(space) => {
					let plugins = self.bar.as_ref().map(|b| b.read(cx).space_plugins().to_vec()).unwrap_or_default();
					Head::Space { space: space.clone(), page: Some(*page), active_plugin: None, plugins, counts: self.tab_counts(space, cx) }
				}
				// The spaces are being read.
				None => Head::Named { title: page.name().into() },
			},
			Place::Plugin { space: id, plugin } => match spaces.iter().find(|space| &space.id == id) {
				Some(space) => {
					let plugins = self.bar.as_ref().map(|b| b.read(cx).space_plugins().to_vec()).unwrap_or_default();
					Head::Space { space: space.clone(), page: None, active_plugin: Some(plugin.clone()), plugins, counts: self.tab_counts(space, cx) }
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
				let space = self.feed.read(cx).data().deadlines.ready().and_then(|lists| {
					lists
						.open
						.iter()
						.chain(&lists.done_today)
						.find(|d| d.id == deadline_id)
						.and_then(|d| spaces.iter().find(|s| s.id == d.space_id))
						.cloned()
				});
				Head::CheatSheet { space, deadline_id, deadline_name, can_export, printing, page: self.cheat_sheet.clone() }
			}
			other => Head::Named { title: other.name() },
		}
	}

	/// Builds a frozen-model renderer closure for `place`, cached in `self.models` and reusable
	/// during the 420 ms directional Page Travel window without entity duplication.
	fn page_renderer(&mut self, place: &Place, frame: &Entity<Frame>, cx: &App) -> PageRenderer {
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
				Rc::new(move |room, window, cx| quiet::home(&model, room, window, cx))
			}
			Place::Study => {
				let (frame_ref, study) = (frame.clone(), self.study.clone());
				let space = study.read(cx).space.clone();
				let start_ver = self.lesson_start.version;
				let model = self.models.study.of((changes.feed, changes.study, now, start_ver, space), || StudyModel::new(feed, now, frame_ref, study, cx));
				Rc::new(move |room, window, cx| quiet::study(&model, room, window, cx))
			}
			Place::Ask(chat_id) => {
				let (frame_ref, ask, last) = (frame.clone(), self.ask_page.clone(), self.last_space.clone());
				let model = self.models.ask.of((changes.feed, changes.ask, now, chat_id.clone(), last.clone()), || {
					AskModel::new(feed, frame_ref, ask, last.as_ref(), now, cx)
				});
				Rc::new(move |room, window, cx| quiet::ask(&model, room, window, cx))
			}
			Place::SavedLesson(_) => {
				let (lesson, open) = (self.lesson.clone(), self.activity.is_open());
				let space = self.lesson.read(cx).space().or(self.lesson_space_hint.as_ref()).cloned();
				let dock_width = self.view_state.state().pane_width(DOCK_WIDTH_KEY, DOCK_MIN_W, 1200.);
				let dock_key = dock_width.map(|w| w.round() as i32);
				let frame_ref = frame.clone();
				let model = self.models.lesson.of((changes.feed, changes.lesson, space.clone(), open, dock_key), || LessonModel::new(feed.data(), space.as_ref(), frame_ref, lesson, open, dock_width));
				Rc::new(move |room, window, cx| quiet::lesson(&model, room, window, cx))
			}
			Place::Mock { .. } => {
				let (mock, frame_ref) = (self.mock.clone(), frame.clone());
				Rc::new(move |room, window, cx| quiet::mock(&mock, &frame_ref, room, window, cx))
			}
			Place::Space { id, page: SpacePage::Progress } => {
				let entities = (frame.clone(), self.progress.clone());
				let folds = &self.view_state.state().folds;
				let model = self.models.progress.of((changes.feed, changes.progress, now, Some(id.clone())), || ProgressModel::new(feed, Some(id), now, entities, folds, cx));
				let space = ElementId::Name(format!("space:{id}").into());
				Rc::new(move |room, window, cx| window.with_element_namespace(space.clone(), |window| quiet::progress(&model, room, window, cx)))
			}
			Place::NoSpace(SpacePage::Progress) => {
				let entities = (frame.clone(), self.progress.clone());
				let folds = &self.view_state.state().folds;
				let model = self.models.progress.of((changes.feed, changes.progress, now, None), || ProgressModel::new(feed, None, now, entities, folds, cx));
				Rc::new(move |room, window, cx| window.with_element_namespace("space:no-space", |window| quiet::progress(&model, room, window, cx)))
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
				Rc::new(move |room, window, cx| quiet::cheat_sheet(&model, room, window, cx))
			}
			Place::Settings => {
				let text_size = self.view_state.state().text_size;
				let size_key = (text_size * 100.0).round() as i32;
				let (frame_ref, page_ref, update_snapshot) = (frame.clone(), self.settings.clone(), self.update_snapshot());
				let model = self.models.settings.of((changes.settings, size_key), || SettingsModel { frame: frame_ref, page: page_ref, text_size, update_snapshot });
				Rc::new(move |room, window, cx| quiet::settings(&model, room, window, cx))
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
				Rc::new(move |room, _, cx| quiet::plugin_tab(&model, room, cx))
			}
			Place::Gone(_) => {
				let frame_ref = frame.clone();
				Rc::new(move |_, _, _| not_built::gone(&frame_ref))
			}
		}
	}

	fn files_page(&mut self, id: Option<&SharedString>, frame: &Entity<Frame>, cx: &App) -> PageRenderer {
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
			Rc::new(move |room, window, cx| window.with_element_namespace(ns.clone(), |window| quiet::files(&model, room, window, cx)))
		} else {
			Rc::new(move |room, window, cx| quiet::files(&model, room, window, cx))
		}
	}

	fn graph_page(&mut self, id: Option<&SharedString>, frame: &Entity<Frame>, cx: &App) -> PageRenderer {
		let (feed, changes) = (self.feed.read(cx), self.changes);
		let (frame_ref, graph) = (frame.clone(), self.graph.clone());
		let model = self.models.graph.of((changes.feed, changes.graph, id.cloned()), || GraphModel::new(feed, frame_ref, graph, cx));
		Rc::new(move |room, window, cx| quiet::graph(&model, room, window, cx))
	}

	fn deadlines_page(&mut self, id: Option<&SharedString>, frame: &Entity<Frame>, cx: &App) -> PageRenderer {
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
			Rc::new(move |room, window, cx| window.with_element_namespace(ns.clone(), |window| quiet::deadlines(&model, room, window, cx)))
		} else {
			Rc::new(move |room, window, cx| quiet::deadlines(&model, room, window, cx))
		}
	}

	fn deadline_detail_page(&mut self, id: &SharedString, frame: &Entity<Frame>, cx: &App) -> PageRenderer {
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
		Rc::new(move |room, window, cx| window.with_element_namespace(ns.clone(), |window| quiet::deadline_detail(&model, room, window, cx)))
	}

	/// The page area: renders the current page live and, during the 420 ms directional Page Travel
	/// window, slides the frozen outgoing snapshot simultaneously alongside it.
	pub(super) fn page_area(&mut self, frame: &Entity<Frame>, window: &mut Window, cx: &App) -> (AnyElement, Place) {
		let shown = self.place.shown().clone();
		let incoming = self.page_renderer(&shown, frame, cx);
		self.place.remember(shown.clone(), incoming.clone());
		let area = self.place.draw(incoming, window, cx);
		(area, shown)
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
