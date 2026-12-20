//! Each place's head and page, composed for its room from its model, which is kept between frames
//! and built again only once what it reads changed. An address that leads nowhere has the gone page
//! under its head.

use std::rc::Rc;

use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Context, ElementId, Entity, SharedString, Subscription, Window, div};

use super::Frame;
use crate::kit::gone;
use crate::look::compose::{DeadlineHead, Head, SharedSkyModel};
use crate::look::quiet::{self, DeadlineDetailModel, NewSpaceModel, PluginTabModel, SettingsModel};
use crate::motion::travel::PageRenderer;
use crate::pages::ask::AskModel;
use crate::pages::graph::GraphModel;
use crate::pages::lesson::{CitationOpened, LessonModel};
use crate::pages::progress::ProgressModel;
use crate::pages::{Place, SpacePage};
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
			// The space's page, and every page with the space's sidebar, whose lists the page keeps.
			Self::observe_page(&self.progress, |c| c.progress += 1, |p| matches!(p, Place::Space { .. } | Place::Plugin { .. } | Place::Deadline(_) | Place::SavedLesson(_)), cx),
			cx.observe(&self.lesson, |frame, _, cx| {
				frame.changes.lesson += 1;
				frame.sync_lesson_plan_right_column(cx);
				if matches!(frame.place.shown(), Place::SavedLesson(_)) {
					let space = frame.ambient_sky_space(cx);
					frame.sync_ambient_sky(space, cx);
					cx.notify();
				}
			}),
			cx.subscribe(&self.lesson, |frame, _, event: &CitationOpened, cx| {
				frame.open_right_file(event.workspace_key.clone(), event.file.file_id.clone(), event.file.page, event.file.opened_from_chat, cx);
			}),
			Self::observe_page(&self.ask_page, |c| c.ask += 1, |p| matches!(p, Place::Space { page: Sp::Progress, .. } | Place::NewSpace), cx),
			Self::observe_page(&self.files, |c| c.files += 1, |p| matches!(p, Place::Space { page: Sp::Progress, .. } | Place::SavedLesson(_)), cx),
			cx.observe(&self.file_tools, |_, _, cx| cx.notify()),
			Self::observe_page(&self.mock, |_| {}, |p| matches!(p, Place::Mock { .. }), cx),
			Self::observe_page(&self.deadline_detail, |c| c.deadline_detail += 1, |p| matches!(p, Place::Deadline(_)), cx),
			Self::observe_page(&self.graph, |c| c.graph += 1, |p| matches!(p, Place::Space { .. } | Place::Graph | Place::SavedLesson(_)), cx),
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

	pub(super) fn head(&mut self, spaces: &[Space], cx: &App) -> Head {
		let place = self.place.shown().clone();
		match &place {
			Place::NewSpace => Head::NewSpace,
			Place::Space { id, page } => match spaces.iter().find(|space| &space.id == id) {
				Some(space) => {
					let plugins = self.bar.as_ref().map(|b| b.read(cx).space_plugins().to_vec()).unwrap_or_default();
					Head::Space { space: space.clone(), page: Some(*page), active_plugin: None, plugins }
				}
				// The spaces are being read.
				None => Head::Named,
			},
			Place::Plugin { space: id, plugin } => match spaces.iter().find(|space| &space.id == id) {
				Some(space) => {
					let plugins = self.bar.as_ref().map(|b| b.read(cx).space_plugins().to_vec()).unwrap_or_default();
					Head::Space { space: space.clone(), page: None, active_plugin: Some(plugin.clone()), plugins }
				}
				None => Head::Named,
			},
			Place::SavedLesson(lesson_id) => {
				let feed_data = self.feed.read(cx).data();
				let space_id = self
					.lesson
					.read(cx)
					.space()
					.or(self.lesson_space_hint.as_ref())
					.or_else(|| feed_data.lessons.ready()?.iter().find(|row| row.id == *lesson_id)?.space_id.as_ref());
				let all_spaces = feed_data.spaces.ready().map(Vec::as_slice).unwrap_or(spaces);
				Head::Lesson { space: all_spaces.iter().find(|s| Some(&s.id) == space_id).cloned(), lesson: self.lesson.clone(), plugins: self.bar.clone() }
			}
			Place::Mock { space, .. } => {
				Head::Mock { space: spaces.iter().find(|open| &open.id == space).cloned(), mock: self.mock.clone() }
			}
			Place::Deadline(_) => match self.deadline_detail.read(cx).detail() {
				Some(detail) => Head::Deadline(DeadlineHead {
					space: spaces.iter().find(|open| open.id == detail.space_id).cloned(),
					title: detail.deadline.name.clone(),
					detail: self.deadline_detail.clone(),
				}),
				None => Head::Named,
			},
			_ => Head::Named,
		}
	}

	pub(super) fn cached_ask_model(&mut self, space: SharedString, cx: &App) -> Rc<AskModel> {
		let (feed, changes) = (self.feed.read(cx), self.changes);
		let fv = changes.feed;
		let overview = (fv.spaces, fv.deadlines, fv.progress, fv.teacher);
		let ask = self.ask_page.clone();
		let start_state = &self.lesson_start;
		let space_ref = space.clone();
		self.models.ask.of((overview, fv.models, changes.ask, space, start_state.version), || {
			AskModel::new(feed, ask, &space_ref, start_state, cx)
		})
	}

	/// Builds a frozen-model renderer closure for `place`, cached in `self.models` and reusable
	/// during the 420 ms directional Page Travel window without entity duplication.
	fn page_renderer(&mut self, place: &Place, frame: &Entity<Frame>, cx: &App) -> PageRenderer {
		let (feed, changes) = (self.feed.read(cx), self.changes);
		match place {
			Place::NewSpace => {
				let (frame_ref, opening, fv, add_failed) = (frame.clone(), self.opening, changes.feed, self.add_space_failed);
				let model = self.models.new_space.of((opening, fv.spaces, add_failed), || NewSpaceModel { frame: frame_ref, opening, spaces: feed.data().spaces.clone(), add_failed });
				Rc::new(move |room, _, window, cx| quiet::new_space(&model, room, window, cx))
			}
			Place::SavedLesson(id) => self.lesson_page(id, frame, cx),
			Place::Mock { .. } => {
				let (mock, frame_ref) = (self.mock.clone(), frame.clone());
				Rc::new(move |room, _, window, cx| quiet::mock(&mock, &frame_ref, room, window, cx))
			}
			Place::Space { id, page: SpacePage::Progress } => self.progress_page(id, frame, cx),
			Place::Deadline(id) => self.deadline_detail_page(id, frame, cx),
			Place::Space { page: SpacePage::Graph, .. } | Place::Graph => Rc::new(|_, _, _, _| div().into_any_element()),
			Place::Settings => {
				let text_size = self.view_state.state().text_size;
				let size_key = (text_size * 100.0).round() as i32;
				let (frame_ref, page_ref, update_snapshot) = (frame.clone(), self.settings.clone(), self.update_snapshot());
				let model = self.models.settings.of((changes.settings, size_key), || SettingsModel { frame: frame_ref, page: page_ref, text_size, update_snapshot });
				Rc::new(move |room, _, window, cx| quiet::settings(&model, room, window, cx))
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
				Rc::new(move |room, _, _, cx| quiet::plugin_tab(&model, room, cx))
			}
			Place::Gone(_) => {
				let frame_ref = frame.clone();
				Rc::new(move |_, _, _, _| gone::gone(&frame_ref))
			}
		}
	}

	pub(super) fn build_shared_sky(&mut self, frame: &Entity<Frame>, cx: &App) -> SharedSkyModel {
		let shown = self.place.shown();
		let in_graph = matches!(shown, Place::Space { page: SpacePage::Graph, .. } | Place::Graph);
		let space = if in_graph { shown.space().cloned() } else { self.ambient_sky_space(cx) };
		let show_sky = in_graph || space.is_some();
		let lesson_focus = matches!(shown, Place::SavedLesson(_)).then(|| self.lesson.read(cx).sky_focus());
		let (feed, changes) = (self.feed.read(cx), self.changes);
		let (frame_ref, graph) = (frame.clone(), self.graph.clone());
		let space_teacher = (changes.feed.spaces, changes.feed.teacher);
		let graph = self.models.graph.of((space_teacher, changes.graph, space.clone()), || GraphModel::new(feed, frame_ref, graph, cx));
		SharedSkyModel { graph, in_graph, show_sky, lesson_focus, space }
	}

	/// Opens `space`'s Graph page (`SpacePage::Graph`) focused on `topic_id`, keeping any active
	/// lesson recorded so closing Graph returns straight to it.
	pub(crate) fn open_space_graph_topic(&mut self, space: SharedString, topic_id: SharedString, cx: &mut Context<Self>) {
		self.go(Place::Space { id: space, page: SpacePage::Graph }, cx);
		self.graph.update(cx, |graph, cx| graph.focus_topic(topic_id, None, cx));
	}

	/// Leaves Graph back to the exact place open before Graph (such as an open lesson), or falls
	/// back to the space's landing / start place when Graph was opened directly.
	pub(crate) fn close_graph(&mut self, cx: &mut Context<Self>) {
		let fallback = match self.place.shown().clone() {
			Place::Space { id, page: SpacePage::Graph } => self.space_landing(&id, cx),
			Place::Graph => self.start_place(cx),
			_ => return,
		};
		let target = self
			.graph_return_place
			.take()
			.filter(|place| *place != *self.place.shown() && !self.gone(place, cx))
			.unwrap_or(fallback);
		self.go(target, cx);
	}

	/// The open space whose ambient constellation sky sits behind the current non-Graph page.
	pub(super) fn ambient_sky_space(&self, cx: &App) -> Option<SharedString> {
		let space = match self.place.shown() {
			Place::Space { id, page: SpacePage::Progress } => Some(id.clone()),
			Place::SavedLesson(chat_id) => self
				.lesson
				.read(cx)
				.space()
				.cloned()
				.or_else(|| self.lesson_space_hint.clone())
				.or_else(|| self.lesson_space_id(chat_id, cx)),
			_ => None,
		}?;
		(!self.gone(&Place::Space { id: space.clone(), page: SpacePage::Progress }, cx)).then_some(space)
	}

	pub(super) fn ambient_sky_space_for(&self, place: &Place, cx: &App) -> Option<SharedString> {
		let space = match place {
			Place::Space { id, page: SpacePage::Progress } => Some(id.clone()),
			Place::SavedLesson(chat_id) => self.lesson_space_hint.clone().or_else(|| self.lesson_space_id(chat_id, cx)),
			_ => None,
		}?;
		(!self.gone(&Place::Space { id: space.clone(), page: SpacePage::Progress }, cx)).then_some(space)
	}

	pub(super) fn seed_graph_for(&self, space_id: &SharedString, cx: &App) -> Option<(u64, crate::records::graph::GraphData)> {
		let feed = self.feed.read(cx);
		let ver = feed.versions().progress;
		let progress = feed.data().progress.get(space_id)?.ready()?;
		Some((ver, progress.seed_graph_data(space_id.clone())))
	}

	pub(super) fn sync_ambient_sky(&mut self, space: Option<SharedString>, cx: &mut Context<Self>) {
		let seed = space.as_ref().and_then(|id| self.seed_graph_for(id, cx));
		self.graph.update(cx, |graph, cx| graph.sync_ambient_space(space, seed, cx));
	}

	pub(super) fn note_graph_return(&mut self, next: &Place) {
		let prev = self.place.shown().clone();
		let was_graph = matches!(prev, Place::Space { page: SpacePage::Graph, .. } | Place::Graph);
		let to_graph = matches!(next, Place::Space { page: SpacePage::Graph, .. } | Place::Graph);
		if !was_graph && to_graph {
			self.graph_return_place = Some(prev);
		} else if was_graph && !to_graph {
			self.graph_return_place = None;
		}
	}

	pub(super) fn leave_graph_place(&mut self, next: &Place, cx: &mut Context<Self>) {
		let next_space = self.ambient_sky_space_for(next, cx);
		let seed = self.graph.read(cx).scope.clone().or_else(|| next_space.clone()).and_then(|id| self.seed_graph_for(&id, cx)).map(|(_, data)| data);
		self.graph.update(cx, |graph, cx| graph.leave_graph_to_ambient(next_space.is_some(), seed, cx));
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
		Rc::new(move |room, _, window, cx| window.with_element_namespace(ns.clone(), |window| quiet::deadline_detail(&model, room, window, cx)))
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
	pub(super) progress: u64,
	pub(super) lesson: u64,
	pub(super) ask: u64,
	pub(super) files: u64,
	pub(super) deadline_detail: u64,
	pub(super) graph: u64,
	pub(super) settings: u64,
}

type OverviewFeed = (u64, u64, u64, u64);
type SpaceTeacherFeed = (u64, u64);
type ProgressExtraKey = (u64, u64, u64, u64, u64, u64);
type ProgressKey = (OverviewFeed, u64, i64, SharedString, ProgressExtraKey);
/// What Ideas in a lesson reads beyond the lesson: the deadlines and progress versions, and the
/// open file.
type LessonIdeasKey = (u64, u64, Option<SharedString>);
type LessonKey = (SpaceTeacherFeed, u64, u64, Option<SharedString>, Option<i32>, LessonIdeasKey);
type AskKey = (OverviewFeed, u64, u64, SharedString, u64);
type DeadlineDetailKey = (SpaceTeacherFeed, u64, i64, SharedString);
type GraphKey = (SpaceTeacherFeed, u64, Option<SharedString>);

/// The pages' models, each kept with what it was built from: the changes counted, the time and
/// the frame's own state it reads.
#[derive(Default)]
pub(super) struct Models {
	spaces: CachedSpaces,
	pub(super) progress: Kept<ProgressKey, ProgressModel>,
	pub(super) lesson: Kept<LessonKey, LessonModel>,
	ask: Kept<AskKey, AskModel>,
	/// Kept by whether the window still opens, the spaces' changes and whether a new space failed.
	new_space: Kept<(bool, u64, bool), NewSpaceModel>,
	deadline_detail: Kept<DeadlineDetailKey, DeadlineDetailModel>,
	graph: Kept<GraphKey, GraphModel>,
	settings: Kept<(u64, i32), SettingsModel>,
}

/// A model kept between frames with what it was built from, and built again only once that
/// changed.
pub(super) struct Kept<K, M>(Option<(K, Rc<M>)>);

impl<K, M> Default for Kept<K, M> {
	fn default() -> Self {
		Kept(None)
	}
}

impl<K: PartialEq, M> Kept<K, M> {
	pub(super) fn of(&mut self, key: K, build: impl FnOnce() -> M) -> Rc<M> {
		if let Some((built, model)) = &self.0
			&& *built == key
		{
			return model.clone();
		}
		let model = Rc::new(build());
		self.0 = Some((key, model.clone()));
		model
	}

	/// The model kept, if `ours` says it was built for what is asked, whatever changed since.
	pub(super) fn held(&self, ours: impl Fn(&K) -> bool) -> Option<Rc<M>> {
		self.0.as_ref().filter(|(built, _)| ours(built)).map(|(_, model)| model.clone())
	}
}
