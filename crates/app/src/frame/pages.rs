//! Each place's head and page, composed for its room from its model, which is kept between frames
//! and built again only once what it reads changed. An address that leads nowhere has the gone page
//! under its head.

use std::rc::Rc;

use gpui_kit::{AnyElement, App, Context, ElementId, Entity, SharedString, Subscription, Window};

use super::Frame;
use crate::derive::lesson_dock::{DOCK_MIN_W, DOCK_WIDTH_KEY};
use crate::derive::progress::{Cell, fact_cells, upcoming};
use crate::kit::files_tab::model::SPLIT_WIDTH_KEY;
use crate::kit::gone;
use crate::look::compose::{DeadlineHead, Head, TabCounts};
use crate::look::quiet::{self, DeadlineDetailModel, DeadlinesModel, FilesModel, PluginTabModel, SettingsModel};
use crate::motion::travel::PageRenderer;
use crate::pages::ask::AskModel;
use crate::pages::cheat_sheet::CheatSheetModel;
use crate::pages::graph::GraphModel;
use crate::pages::home::HomeModel;
use crate::pages::lesson::LessonModel;
use crate::pages::progress::ProgressModel;
use crate::pages::{Place, SpacePage};
use crate::records::Read;
use crate::records::feed::FeedVersions;
use crate::records::spaces::Space;

/// Shared space slices rebuilt only when `FeedVersions::spaces` changes.
#[derive(Clone, Default)]
pub(super) struct SpaceLists {
	pub(super) all: Rc<[Space]>,
	pub(super) open: Rc<[Space]>,
	pub(super) closed: Rc<[Space]>,
}

/// Cached `all`, `open`, and `closed` space slices rebuilt only when `FeedVersions::spaces` changes.
#[derive(Default)]
struct CachedSpaces {
	version: Option<u64>,
	lists: SpaceLists,
}

impl Frame {
	fn observe_page<T: 'static>(entity: &Entity<T>, bump: fn(&mut Changes), shown: fn(&Place) -> bool, cx: &mut Context<Self>) -> Subscription {
		cx.observe(entity, move |frame, _, cx| {
			bump(&mut frame.changes);
			if shown(frame.place.shown()) {
				cx.notify();
			}
		})
	}

	pub(super) fn observe_pages(&self, cx: &mut Context<Self>) -> Vec<Subscription> {
		use crate::pages::SpacePage as Sp;
		vec![
			Self::observe_page(&self.home, |c| c.home += 1, |p| *p == Place::Home, cx),
			Self::observe_page(&self.progress, |c| c.progress += 1, |p| matches!(p, Place::Space { page: Sp::Progress, .. }), cx),
			Self::observe_page(&self.lesson, |c| c.lesson += 1, |p| matches!(p, Place::SavedLesson(_)), cx),
			Self::observe_page(
				&self.ask_page,
				|c| c.ask += 1,
				|p| matches!(p, Place::Home | Place::Space { page: Sp::Progress, .. } | Place::Study(_) | Place::SavedLesson(_)),
				cx,
			),
			Self::observe_page(&self.files, |c| c.files += 1, |p| matches!(p, Place::Space { page: Sp::Files, .. }), cx),
			cx.observe(&self.file_tree, |_, _, cx| cx.notify()),
			Self::observe_page(&self.mock, |_| {}, |p| matches!(p, Place::Mock { .. }), cx),
			Self::observe_page(&self.deadlines, |c| c.deadlines += 1, |p| matches!(p, Place::Space { page: Sp::Deadlines, .. }), cx),
			Self::observe_page(&self.deadline_detail, |c| c.deadline_detail += 1, |p| matches!(p, Place::Deadline(_)), cx),
			Self::observe_page(&self.cheat_sheet, |c| c.cheat_sheet += 1, |p| matches!(p, Place::CheatSheet(_)), cx),
			Self::observe_page(&self.graph, |c| c.graph += 1, |p| matches!(p, Place::Space { page: Sp::Graph, .. } | Place::Graph), cx),
			Self::observe_page(&self.settings, |c| c.settings += 1, |p| matches!(p, Place::Settings), cx),
		]
	}

	/// Returns cached space slices, rebuilding only when `changes.feed.spaces` moves.
	pub(super) fn space_lists(&mut self, cx: &App) -> SpaceLists {
		let ver = self.changes.feed.spaces;
		if self.models.spaces.version == Some(ver) {
			return self.models.spaces.lists.clone();
		}
		let all: Rc<[Space]> = self.feed.read(cx).data().spaces.ready().into_iter().flatten().cloned().collect::<Vec<_>>().into();
		let open: Rc<[Space]> = all.iter().filter(|space| !space.closed).cloned().collect::<Vec<_>>().into();
		let closed: Rc<[Space]> = all.iter().filter(|space| space.closed).cloned().collect::<Vec<_>>().into();
		let lists = SpaceLists { all, open, closed };
		self.models.spaces = CachedSpaces { version: Some(ver), lists: lists.clone() };
		lists
	}

	/// The counts beside `space`'s tabs, from the feed, cached until progress, deadlines, `now`,
	/// or new-file count changes.
	fn tab_counts(&mut self, space: &Space, cx: &App) -> TabCounts {
		let on_files = matches!(self.place.shown(), Place::Space { page: SpacePage::Files, .. });
		let files_new = !on_files && self.new_file_count(space) > 0;
		let key = (self.changes.feed.progress, self.changes.feed.deadlines, self.now, space.id.clone(), space.file_count, files_new);
		let data = self.feed.read(cx).data();
		let now = self.now;
		*self.models.tab_counts.of(key, || {
			let studied = data.progress.get(&space.id).and_then(Read::ready).filter(|progress| !progress.facts.is_empty()).map(|progress| {
				let studied = fact_cells(&progress.facts).iter().filter(|cell| **cell != Cell::NotStudied).count();
				(studied as f32 * 100. / progress.facts.len() as f32).round() as u32
			});
			let deadlines = data.deadlines.ready().map(|deadlines| {
				let open: Vec<_> = deadlines.open.iter().filter(|d| d.space_id == space.id).collect();
				upcoming(&open, now).len()
			});
			TabCounts { studied, files: space.file_count, deadlines, files_new }
		})
	}

	pub(super) fn head(&mut self, spaces: &[Space], cx: &App) -> Head {
		let place = self.place.shown().clone();
		match &place {
			Place::Home => Head::Home,
			Place::Space { id, page } => match spaces.iter().find(|space| &space.id == id) {
				Some(space) => {
					let plugins = self.bar.as_ref().map(|b| b.read(cx).space_plugins().to_vec()).unwrap_or_default();
					let counts = self.tab_counts(space, cx);
					Head::Space { space: space.clone(), page: Some(*page), active_plugin: None, plugins, counts }
				}
				// The spaces are being read.
				None => Head::Named,
			},
			Place::Plugin { space: id, plugin } => match spaces.iter().find(|space| &space.id == id) {
				Some(space) => {
					let plugins = self.bar.as_ref().map(|b| b.read(cx).space_plugins().to_vec()).unwrap_or_default();
					let counts = self.tab_counts(space, cx);
					Head::Space { space: space.clone(), page: None, active_plugin: Some(plugin.clone()), plugins, counts }
				}
				None => Head::Named,
			},
			Place::SavedLesson(_) => {
				let space_id = self.lesson.read(cx).space().or(self.lesson_space_hint.as_ref());
				let sessions_open = self.ask_page.read(cx).lesson_sidebar_open();
				let all_spaces = self.feed.read(cx).data().spaces.ready().map(Vec::as_slice).unwrap_or(spaces);
				Head::Lesson { space: all_spaces.iter().find(|s| Some(&s.id) == space_id).cloned(), lesson: self.lesson.clone(), plugins: self.bar.clone(), sessions_open }
			}
			Place::Study(Some(_)) => {
				let space_id = self.ask_page.read(cx).active_chat_space_id();
				let all_spaces = self.feed.read(cx).data().spaces.ready().map(Vec::as_slice).unwrap_or(spaces);
				Head::Talk { space: space_id.as_ref().and_then(|id| all_spaces.iter().find(|s| &s.id == id).cloned()), ask: self.ask_page.clone() }
			}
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
				None => Head::Named,
			},
			Place::CheatSheet(_) => {
				let (deadline_id, deadline_name, can_export, printing) = self.cheat_sheet.read(cx).head_info();
				let space = gs_core::study::cheat_sheet::space_id_from_sheet_key(&deadline_id)
					.and_then(|sid| spaces.iter().find(|s| s.id.as_ref() == sid).cloned())
					.or_else(|| {
						self.feed.read(cx).data().deadlines.ready().and_then(|lists| {
							lists
								.open
								.iter()
								.chain(&lists.done_today)
								.find(|d| d.id == deadline_id)
								.and_then(|d| spaces.iter().find(|s| s.id == d.space_id))
								.cloned()
						})
					});
				Head::CheatSheet { space, deadline_id, deadline_name, can_export, printing, page: self.cheat_sheet.clone() }
			}
			_ => Head::Named,
		}
	}

	fn cached_ask_model(&mut self, frame: &Entity<Frame>, chat_id: Option<SharedString>, space: Option<SharedString>, cx: &App) -> Rc<AskModel> {
		let (feed, changes, now) = (self.feed.read(cx), self.changes, self.now);
		let fv = changes.feed;
		let overview = (fv.spaces, fv.deadlines, fv.progress, fv.teacher);
		let (frame_ref, ask) = (frame.clone(), self.ask_page.clone());
		let start_state = &self.lesson_start;
		let space_ref = space.clone();
		self.models.ask.of((overview, fv.models, changes.ask, now, chat_id, space, start_state.version), || {
			AskModel::new(feed, frame_ref, ask, space_ref.as_ref(), start_state, now, cx)
		})
	}

	/// Builds a frozen-model renderer closure for `place`, cached in `self.models` and reusable
	/// during the 420 ms directional Page Travel window without entity duplication.
	fn page_renderer(&mut self, place: &Place, frame: &Entity<Frame>, cx: &App) -> PageRenderer {
		let (feed, changes) = (self.feed.read(cx), self.changes);
		let fv = changes.feed;
		let space_teacher = (fv.spaces, fv.teacher);
		match place {
			Place::Home => self.home_page(frame, cx),
			Place::Study(chat_id) => {
				let model = self.cached_ask_model(frame, chat_id.clone(), self.last_space.clone(), cx);
				Rc::new(move |room, window, cx| quiet::ask(&model, room, window, cx))
			}
			Place::SavedLesson(chat_id) => {
				let (lesson, open) = (self.lesson.clone(), self.activity.is_open());
				let space = self.lesson.read(cx).space().or(self.lesson_space_hint.as_ref()).cloned();
				let dock_width = self.view_state.state().pane_width(DOCK_WIDTH_KEY, DOCK_MIN_W, 1200.);
				let dock_key = dock_width.map(|w| w.round() as i32);
				let frame_ref = frame.clone();
				let model = self.models.lesson.of((space_teacher, fv.models, changes.lesson, space.clone(), open, dock_key), || LessonModel::new(feed.data(), space.as_ref(), frame_ref, lesson, open, dock_width));
				let sidebar_state = self.ask_page.read(cx).lesson_sidebar_state();
				let sessions_model = (sidebar_state.open || sidebar_state.changed.is_some()).then(|| self.cached_ask_model(frame, None, self.last_space.clone(), cx));
				let active_id = chat_id.clone();
				Rc::new(move |room, window, cx| quiet::study_lesson(&model, sessions_model.as_deref(), &active_id, room, window, cx))
			}
			Place::Mock { .. } => {
				let (mock, frame_ref) = (self.mock.clone(), frame.clone());
				Rc::new(move |room, window, cx| quiet::mock(&mock, &frame_ref, room, window, cx))
			}
			Place::Space { id, page: SpacePage::Progress } => self.progress_page(id, frame, cx),
			Place::Space { id, page: SpacePage::Files } => self.files_page(id, frame, cx),
			Place::Space { id, page: SpacePage::Deadlines } => self.deadlines_page(id, frame, cx),
			Place::Deadline(id) => self.deadline_detail_page(id, frame, cx),
			Place::Space { id, page: SpacePage::Graph } => self.graph_page(Some(id), frame, cx),
			Place::Graph => self.graph_page(None, frame, cx),
			Place::CheatSheet(deadline_id) => {
				let sheet = self.cheat_sheet.clone();
				let model = self.models.cheat_sheet.of((fv.teacher, changes.cheat_sheet, deadline_id.clone()), || CheatSheetModel::new(feed, sheet, cx));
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
				Rc::new(move |_, _, _| gone::gone(&frame_ref))
			}
		}
	}

	fn home_page(&mut self, frame: &Entity<Frame>, cx: &App) -> PageRenderer {
		let ask_model = self.cached_ask_model(frame, None, self.last_space.clone(), cx);
		let (feed, corner, changes, now) = (self.feed.read(cx), &self.corner, self.changes, self.now);
		let fv = changes.feed;
		let overview = (fv.spaces, fv.deadlines, fv.progress, fv.teacher);
		let entities = (frame.clone(), self.home.clone());
		let extra = (fv.lessons, fv.models, changes.ask, self.lesson_start.version, self.last_space.clone());
		let model = self.models.home.of((overview, changes.home, now, corner.version, extra), || {
			let right_gap = super::corner::right_column_gap(feed, corner, None);
			HomeModel::new(feed, now, entities, ask_model, right_gap, cx)
		});
		Rc::new(move |room, window, cx| quiet::home(&model, room, window, cx))
	}

	fn progress_page(&mut self, id: &SharedString, frame: &Entity<Frame>, cx: &App) -> PageRenderer {
		let ask_model = self.cached_ask_model(frame, None, Some(id.clone()), cx);
		let (feed, corner, changes, now) = (self.feed.read(cx), &self.corner, self.changes, self.now);
		let fv = changes.feed;
		let overview = (fv.spaces, fv.deadlines, fv.progress, fv.teacher);
		let entities = (frame.clone(), self.progress.clone());
		let extra = (fv.lessons, fv.models, changes.ask, corner.version, self.lesson_start.version);
		let model = self.models.progress.of((overview, changes.progress, now, id.clone(), extra), || {
			let right_gap = super::corner::right_column_gap(feed, corner, Some(id.as_ref()));
			ProgressModel::new(feed, id, now, entities, ask_model, right_gap, cx)
		});
		let space = ElementId::Name(format!("space:{id}").into());
		Rc::new(move |room, window, cx| window.with_element_namespace(space.clone(), |window| quiet::progress(&model, room, window, cx)))
	}

	fn files_page(&mut self, id: &SharedString, frame: &Entity<Frame>, cx: &App) -> PageRenderer {
		let (feed, changes, now) = (self.feed.read(cx), self.changes, self.now);
		let color_index = feed.data().spaces.ready().and_then(|spaces| spaces.iter().find(|s| &s.id == id)).map_or(0, |s| s.color_index);
		let teacher = feed.data().teacher_name();
		let split_width = self.view_state.state().pane_width(SPLIT_WIDTH_KEY, 240., 520.);
		let split_key = split_width.map(|w| w.round() as i32);
		let (frame_ref, page_ref) = (frame.clone(), self.files.clone());
		let space_teacher = (changes.feed.spaces, changes.feed.teacher);
		let model = self.models.files.of((space_teacher, changes.files, now, id.clone(), split_key), || FilesModel {
			frame: frame_ref,
			page: page_ref,
			color_index,
			teacher,
			now_ms: now,
			split_width,
		});
		let ns = ElementId::Name(format!("space-files:{id}").into());
		Rc::new(move |room, window, cx| window.with_element_namespace(ns.clone(), |window| quiet::files(&model, room, window, cx)))
	}

	fn graph_page(&mut self, id: Option<&SharedString>, frame: &Entity<Frame>, cx: &App) -> PageRenderer {
		let (feed, changes) = (self.feed.read(cx), self.changes);
		let (frame_ref, graph) = (frame.clone(), self.graph.clone());
		let space_teacher = (changes.feed.spaces, changes.feed.teacher);
		let model = self.models.graph.of((space_teacher, changes.graph, id.cloned()), || GraphModel::new(feed, frame_ref, graph, cx));
		Rc::new(move |room, window, cx| quiet::graph(&model, room, window, cx))
	}

	fn deadlines_page(&mut self, id: &SharedString, frame: &Entity<Frame>, cx: &App) -> PageRenderer {
		let (feed, changes, now) = (self.feed.read(cx), self.changes, self.now);
		let teacher = feed.data().teacher_name();
		let space_info = feed.data().spaces.ready().and_then(|spaces| spaces.iter().find(|s| &s.id == id));
		let color_index = space_info.map_or(0, |s| s.color_index);
		let space_name = space_info.map(|s| s.name.clone()).unwrap_or_default();
		let (frame_ref, page_ref) = (frame.clone(), self.deadlines.clone());
		let space_teacher = (changes.feed.spaces, changes.feed.teacher);
		let model = self.models.deadlines.of((space_teacher, changes.deadlines, now, id.clone()), || DeadlinesModel {
			frame: frame_ref,
			page: page_ref,
			space_name,
			color_index,
			teacher,
			now_ms: now,
		});
		let ns = ElementId::Name(format!("space-deadlines:{id}").into());
		Rc::new(move |room, window, cx| window.with_element_namespace(ns.clone(), |window| quiet::deadlines(&model, room, window, cx)))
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
		let space_teacher = (changes.feed.spaces, changes.feed.teacher);
		let model = self.models.deadline_detail.of((space_teacher, changes.deadline_detail, now, id.clone()), || DeadlineDetailModel {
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
	pub(super) feed: FeedVersions,
	pub(super) home: u64,
	pub(super) progress: u64,
	pub(super) lesson: u64,
	pub(super) ask: u64,
	pub(super) files: u64,
	pub(super) deadlines: u64,
	pub(super) deadline_detail: u64,
	pub(super) cheat_sheet: u64,
	pub(super) graph: u64,
	pub(super) settings: u64,
}

type OverviewFeed = (u64, u64, u64, u64);
type SpaceTeacherFeed = (u64, u64);
type HomeExtraKey = (u64, u64, u64, u64, Option<SharedString>);
type ProgressExtraKey = (u64, u64, u64, u64, u64);
type HomeKey = (OverviewFeed, u64, i64, u64, HomeExtraKey);
type ProgressKey = (OverviewFeed, u64, i64, SharedString, ProgressExtraKey);
type LessonKey = (SpaceTeacherFeed, u64, u64, Option<SharedString>, bool, Option<i32>);
type AskKey = (OverviewFeed, u64, u64, i64, Option<SharedString>, Option<SharedString>, u64);
type FilesKey = (SpaceTeacherFeed, u64, i64, SharedString, Option<i32>);
type DeadlinesKey = (SpaceTeacherFeed, u64, i64, SharedString);
type DeadlineDetailKey = (SpaceTeacherFeed, u64, i64, SharedString);
type CheatSheetKey = (u64, u64, SharedString);
type GraphKey = (SpaceTeacherFeed, u64, Option<SharedString>);
type TabCountsKey = (u64, u64, i64, SharedString, usize, bool);

/// The pages' models, each kept with what it was built from: the changes counted, the time and
/// the frame's own state it reads.
#[derive(Default)]
pub(super) struct Models {
	spaces: CachedSpaces,
	tab_counts: Kept<TabCountsKey, TabCounts>,
	home: Kept<HomeKey, HomeModel>,
	progress: Kept<ProgressKey, ProgressModel>,
	lesson: Kept<LessonKey, LessonModel>,
	ask: Kept<AskKey, AskModel>,
	files: Kept<FilesKey, FilesModel>,
	deadlines: Kept<DeadlinesKey, DeadlinesModel>,
	deadline_detail: Kept<DeadlineDetailKey, DeadlineDetailModel>,
	cheat_sheet: Kept<CheatSheetKey, CheatSheetModel>,
	graph: Kept<GraphKey, GraphModel>,
	settings: Kept<(u64, i32), SettingsModel>,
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
