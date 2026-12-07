//! Moving the window between places: a key's move, Back and Forward through the places visited,
//! starting real lessons through `gs_services`, and a page the teacher opens. Each move tells the
//! services where the window is now, which triggers `lesson_left` when leaving a saved lesson.

use gpui_kit::{App, Context, SharedString, Task};
use gs_base::tasks;
use gs_json::{Json, json};
use gs_services::app::window_page::{WindowPage, set_window_page};

use super::Frame;
use crate::bridge;
use crate::kit::notice::NoticeSpec;
use crate::pages::ask::ask_draft_key;
use crate::pages::lesson::LessonPage;
use crate::pages::mock::MockPage;
use crate::pages::{Place, SpacePage};
use crate::records::Read;
use crate::records::lesson_start::{LessonStartRequest, run_start};
use crate::records::settings_page::patch_general_now;
use crate::route;
use crate::view_state::MOCK_LANGUAGE_KEY;

impl Frame {
	/// Opens at `place` with no change of page drawn, for a window that gets no frames to draw one
	/// in: the self-test's and the tests'.
	pub(crate) fn open_at(&mut self, place: Place, cx: &mut Context<Self>) {
		self.arrive(&place, cx);
		self.history.replace_current(place.clone());
		self.place.set_instant(place);
		self.tell(cx);
	}

	/// Goes to `place`: the page there comes in with the look's page change.
	pub(crate) fn go(&mut self, place: Place, cx: &mut Context<Self>) {
		if self.history.current() != Some(&place) {
			self.history.push(place.clone());
		}
		self.travel(place, cx);
	}

	/// Navigates to `space_id`'s Progress once `Feed` lists it open, so the space's tab is in the
	/// bar as the window arrives.
	pub(crate) fn open_when_space_ready(&mut self, space_id: SharedString, cx: &mut Context<Self>) {
		if self.app.is_none() || self.space_is_open(&space_id, cx) {
			self.go(Place::Space { id: space_id, page: SpacePage::Progress }, cx);
		} else {
			self.pending_space = Some(space_id);
			cx.notify();
		}
	}

	/// Whether `Feed` already lists `id` among the currently open spaces.
	pub(super) fn space_is_open(&self, id: &SharedString, cx: &App) -> bool {
		self.feed.read(cx).data().spaces.ready().is_some_and(|spaces| spaces.iter().any(|space| &space.id == id && !space.closed))
	}

	/// The place before this one that is still there.
	pub(crate) fn back(&mut self, cx: &mut Context<Self>) {
		while let Some(place) = self.history.back() {
			if !self.gone(&place, cx) {
				return self.travel(place, cx);
			}
		}
	}

	/// The place Back left that is still there.
	pub(crate) fn forward(&mut self, cx: &mut Context<Self>) {
		while let Some(place) = self.history.forward() {
			if !self.gone(&place, cx) {
				return self.travel(place, cx);
			}
		}
	}

	fn travel(&mut self, place: Place, cx: &mut Context<Self>) {
		// Any move, Back and Forward too, drops a space still waiting to open.
		self.pending_space = None;
		let changing = place != *self.place.shown();
		let from_space = self.place.shown().space().cloned().or_else(|| self.last_space.clone());
		if changing {
			self.lesson_start.clear_error();
		}
		self.arrive(&place, cx);
		// A page reached before the list has its space open waits for a newer list before it
		// counts as gone: an older list would send it Home.
		self.unlisted = None;
		if self.gone(&place, cx) {
			self.unlisted = self.feed.update(cx, |feed, cx| feed.reread_spaces(cx));
		}
		if changing {
			let to_space = place.space().cloned().or_else(|| self.last_space.clone());
			let open_spaces: Vec<crate::records::spaces::Space> = self.feed.read(cx).data().spaces.ready().into_iter().flatten().filter(|s| !s.closed).cloned().collect();
			self.place.travel_to(place, &open_spaces, from_space.as_deref(), to_space.as_deref(), cx);
			self.follow_on_navigate();
			self.reload_activity(cx);
			self.tell(cx);
		}
		cx.notify();
	}

	/// Whether the shown page's space is gone. A page the window reached before the list had its
	/// space open counts as gone only once a newer read of the spaces has landed.
	pub(super) fn shown_gone(&self, cx: &App) -> bool {
		let awaiting = self.unlisted.is_some_and(|read| self.feed.read(cx).spaces_landed() < read);
		self.gone(self.place.shown(), cx) && !awaiting
	}

	/// A place in a space that is no longer open, once the spaces are read.
	pub(super) fn gone(&self, place: &Place, cx: &App) -> bool {
		match (place.space(), &self.feed.read(cx).data().spaces) {
			(Some(id), Read::Ready(spaces)) => !spaces.iter().any(|space| &space.id == id && !space.closed),
			_ => false,
		}
	}

	/// Detaches page listeners and auxiliary windows when navigating away from the current place.
	fn leave_previous(&mut self, next: &Place, cx: &mut Context<Self>) {
		if self.place.shown() == next {
			return;
		}
		match self.place.shown() {
			Place::SavedLesson(_) => {
				self.lesson.update(cx, LessonPage::leave_chat);
				if let Some(bar) = &self.bar {
					bar.update(cx, crate::lesson_bar::LessonBar::close_lesson_windows);
				}
			}
			Place::Plugin { .. } => {
				if let Some(bar) = &self.bar {
					bar.update(cx, crate::lesson_bar::LessonBar::close_space_plugin);
				}
			}
			Place::Mock { .. } => self.mock.update(cx, MockPage::leave),
			Place::CheatSheet(_) => self.cheat_sheet.update(cx, |sheet, _| sheet.leave_sheet()),
			Place::Space { page: SpacePage::Graph, .. } | Place::Graph => self.graph.update(cx, |graph, _| graph.leave_graph()),
			Place::Space { page: SpacePage::Files, .. } => self.files.update(cx, |files, _| files.leave()),
			Place::Space { page: SpacePage::Deadlines, .. } => self.deadlines.update(cx, |deadlines, _| deadlines.leave()),
			Place::Deadline(_) => self.deadline_detail.update(cx, |detail, _| detail.leave_detail()),
			Place::Study(_) | Place::Home | Place::Space { page: SpacePage::Progress, .. } => {
				if matches!(self.place.shown(), Place::Space { page: SpacePage::Progress, .. }) {
					self.ask_page.update(cx, |ask, cx| ask.set_inline_file(None, cx));
					if matches!(self.progress.read(cx).inline_shown(), crate::pages::progress::MiddleInline::CheatSheet { .. })
						&& !matches!(next, Place::CheatSheet(_))
					{
						self.cheat_sheet.update(cx, |sheet, _| sheet.leave_sheet());
					}
					self.progress.update(cx, crate::pages::progress::ProgressPage::clear_inline_now);
				}
				if !matches!(next, Place::Study(_) | Place::Home | Place::Space { page: SpacePage::Progress, .. }) {
					self.ask_page.update(cx, crate::pages::ask::AskPage::leave_ask);
				}
			}
			Place::Settings => self.settings.update(cx, crate::pages::settings::SettingsPage::leave_settings),
			_ => {}
		}
	}

	/// What a page needs as it is reached: the keys for the frame, then a space's page its space,
	/// Home its field's keys once Home is drawn, and a lesson its record load and live stream.
	fn arrive(&mut self, place: &Place, cx: &mut Context<Self>) {
		self.magnifier = crate::magnifier::UNMAGNIFIED;
		self.field_waits = matches!(place, Place::Study(None));
		let (focus, window) = (self.focus.clone(), self.window);
		cx.defer(move |cx| {
			// An error means the window has closed, and nothing is left to focus.
			window.update(cx, |_, window, cx| window.focus(&focus, cx)).unwrap_or_default();
		});
		self.leave_previous(place, cx);
		match place {
			Place::Home => {
				self.feed.update(cx, |feed, cx| feed.ensure_agent_models(cx));
				let saved = self.lesson_draft(&ask_draft_key(None));
				let picked = self.ask_page.read(cx).space.clone();
				let space = self.new_chat_space_id(picked.as_ref(), cx).map(SharedString::from);
				self.ask_page.update(cx, |ask, cx| ask.open_place(None, saved, space, cx));
			}
			Place::Space { id, page } => {
				self.set_active_space(Some(id.clone()), cx);
				self.progress.update(cx, |progress, _| progress.open(id));
				if *page == SpacePage::Progress {
					self.feed.update(cx, |feed, cx| feed.ensure_agent_models(cx));
					let saved = self.lesson_draft(&ask_draft_key(None));
					self.ask_page.update(cx, |ask, cx| {
						ask.scope_to_space(Some(id.clone()), false, cx);
						ask.open_place(None, saved, Some(id.clone()), cx);
					});
				} else if *page == SpacePage::Files {
					self.files.update(cx, |files, cx| files.open_space(id, self.window, cx));
				} else if *page == SpacePage::Deadlines {
					self.deadlines.update(cx, |deadlines, cx| deadlines.open_space(id, cx));
				} else if *page == SpacePage::Graph {
					self.graph.update(cx, |graph, cx| graph.open_scope(Some(id.clone()), cx));
				}
				self.file_tree.update(cx, |drawer, cx| drawer.sync_active_space(Some(id.clone()), cx));
			}
			Place::Graph => {
				self.graph.update(cx, |graph, cx| graph.open_scope(None, cx));
			}
			Place::Study(chat_id) => {
				self.feed.update(cx, |feed, cx| feed.ensure_agent_models(cx));
				let saved = self.lesson_draft(&ask_draft_key(chat_id.as_ref()));
				let picked = self.ask_page.read(cx).space.clone();
				let space = self.new_chat_space_id(picked.as_ref(), cx).map(SharedString::from);
				self.ask_page.update(cx, |ask, cx| ask.open_place(chat_id.clone(), saved, space, cx));
			}
			Place::Mock { space, mock } => {
				self.set_active_space(Some(space.clone()), cx);
				let language = self.view_state.state().kept(MOCK_LANGUAGE_KEY);
				self.mock.update(cx, |page, cx| page.open(space.clone(), mock.clone(), language, cx));
			}
			Place::Plugin { space, plugin } => {
				self.set_active_space(Some(space.clone()), cx);
				self.file_tree.update(cx, |drawer, cx| drawer.sync_active_space(Some(space.clone()), cx));
				if let Some(bar) = &self.bar
					&& bar.read(cx).can_show_windows()
				{
					let space_name = self
						.feed
						.read(cx)
						.data()
						.spaces
						.ready()
						.and_then(|spaces| spaces.iter().find(|s| &s.id == space))
						.map(|s| s.name.clone())
						.unwrap_or_default();
					bar.update(cx, |bar, cx| bar.open_space_plugin(plugin, space, &space_name, true, cx));
				}
			}
			Place::Deadline(id) => {
				self.deadline_detail.update(cx, |detail, cx| detail.open_deadline(id, cx));
			}
			Place::CheatSheet(deadline_id) => {
				self.cheat_sheet.update(cx, |sheet, cx| sheet.open_deadline(deadline_id.clone(), cx));
			}
			Place::Settings => {
				self.settings.update(cx, crate::pages::settings::SettingsPage::open);
			}
			Place::SavedLesson(chat_id) => {
				self.feed.update(cx, |feed, cx| feed.ensure_agent_models(cx));
				self.ask_page.update(cx, |ask, cx| ask.reset_lesson_sidebar(cx));
				let hint = self.lesson_space_hint.take();
				let prompt = self.lesson_initial_prompt.take();
				let attachments = self.lesson_initial_attachments.take();
				let view = self.view_state.state();
				self.lesson.update(cx, |lesson, cx| lesson.open_chat(chat_id.clone(), hint, prompt, attachments, view, cx));
			}
			_ => {}
		}
	}

	/// Tells the services the window's place, after any telling still under way. Leaving a lesson
	/// triggers `gs_services::vault::pass::lesson_left` inside `set_window_page`.
	pub(super) fn tell(&mut self, cx: &mut Context<Self>) {
		let Some(app) = self.app.clone() else { return };
		let page = told(self.place.shown());
		let before = std::mem::replace(&mut self._telling, Task::ready(()));
		self._telling = cx.background_executor().spawn(async move {
			before.await;
			if let Err(err) = tasks::spawn_blocking("window page", move || set_window_page(&app, page)).await {
				eprintln!("[frame] couldn't tell the services the window's page: {err}");
			}
		});
	}

	/// Whether a lesson start request is currently in flight.
	pub(crate) fn lesson_start_busy(&self) -> bool {
		self.lesson_start.busy_on.is_some()
	}

	/// Clears any inline lesson-start error once the learner edits Home's study field.
	pub(crate) fn clear_lesson_start_error(&mut self, cx: &mut Context<Self>) {
		if self.lesson_start.error.is_some() {
			self.lesson_start.clear_error();
			cx.notify();
		}
	}

	/// Opens `space_id`'s Knowledge Graph and focuses `topic_id` once its graph data is ready.
	pub(crate) fn open_space_topic(&mut self, space_id: SharedString, topic_id: SharedString, cx: &mut Context<Self>) {
		self.go(Place::Space { id: space_id, page: SpacePage::Graph }, cx);
		self.graph.update(cx, |graph, cx| graph.pick_topic_when_ready(topic_id, cx));
	}

	/// Opens `file_id` inline inside `space_id`'s middle sheet (from left `Files`, Graph file chips, etc.).
	pub(crate) fn open_space_file(&mut self, space_id: SharedString, file_id: SharedString, cx: &mut Context<Self>) {
		self.open_inline_file(space_id, file_id, cx);
	}

	/// A topic typed on Study (or tests): creates a real lesson through `gs_services` and opens it.
	pub(crate) fn study_topic(&mut self, space: Option<SharedString>, topic: String, cx: &mut Context<Self>) {
		if topic.trim().is_empty() {
			return;
		}
		let req = LessonStartRequest::Typed { space_id: space, title: topic, picks: Vec::new() };
		self.dispatch_lesson_start(req, None, cx);
	}

	/// A topic typed on Study with optional picked graph facts and attached files.
	pub(crate) fn study_topic_with(
		&mut self,
		space: Option<SharedString>,
		topic: String,
		picks: Vec<Json>,
		attachments: Vec<gs_core::messages::attachments::ChatAttachment>,
		cx: &mut Context<Self>,
	) {
		if topic.trim().is_empty() && picks.is_empty() {
			return;
		}
		let attachments = (!attachments.is_empty()).then_some(attachments);
		let req = LessonStartRequest::Typed { space_id: space, title: topic, picks };
		self.dispatch_lesson_start(req, attachments, cx);
	}

	/// Starts a real lesson on one or more topic ids in `space`.
	pub(crate) fn start_topics_lesson(&mut self, space: Option<SharedString>, topics: Vec<String>, cx: &mut Context<Self>) {
		self.dispatch_lesson_start(LessonStartRequest::Topics { space_id: space, topic_ids: topics }, None, cx);
	}

	/// Starts a real lesson focused on a single picked fact (`id`, `name`, `statement`).
	pub(crate) fn start_fact_lesson(&mut self, space: Option<SharedString>, fact: (String, String, String), cx: &mut Context<Self>) {
		let (id, name, statement) = fact;
		let pick = json!({ "id": id, "name": name, "statement": statement });
		let req = LessonStartRequest::Typed { space_id: space, title: String::new(), picks: vec![pick] };
		self.dispatch_lesson_start(req, None, cx);
	}

	/// Starts a real lesson on a path topic in `space`.
	pub(crate) fn start_path_lesson(&mut self, space: SharedString, topic_id: String, cx: &mut Context<Self>) {
		self.dispatch_lesson_start(LessonStartRequest::PathTopic { space_id: space, topic_id }, None, cx);
	}

	/// Starts or continues a deadline's Study or Work on lesson in `space`.
	pub(crate) fn start_deadline_lesson(&mut self, space: SharedString, deadline_id: SharedString, homework: bool, cx: &mut Context<Self>) {
		self.dispatch_lesson_start(LessonStartRequest::Deadline { space_id: space, deadline_id, homework }, None, cx);
	}

	/// Starts or continues a lesson on files in `space`.
	pub(crate) fn start_files_lesson(&mut self, space: Option<SharedString>, file_ids: Vec<String>, deadline_id: Option<String>, cx: &mut Context<Self>) {
		self.dispatch_lesson_start(LessonStartRequest::Files { space_id: space, file_ids, deadline_id }, None, cx);
	}

	/// Starts a review lesson on one question of a graded mock in `space`.
	pub(crate) fn start_mock_review_lesson(&mut self, space: SharedString, mock_id: String, question_id: String, cx: &mut Context<Self>) {
		self.dispatch_lesson_start(LessonStartRequest::MockQuestion { space_id: space, mock_id, question_id }, None, cx);
	}

	/// Returns Home when finishing a lesson's Done for today.
	pub(crate) fn light_home_deadline(&mut self, _deadline_id: SharedString, cx: &mut Context<Self>) {
		self.go(Place::Home, cx);
	}

	fn dispatch_lesson_start(
		&mut self,
		request: LessonStartRequest,
		attachments: Option<Vec<gs_core::messages::attachments::ChatAttachment>>,
		cx: &mut Context<Self>,
	) {
		let key = request.busy_key();
		let space = request.space_id();
		let from_study = matches!(self.place.shown(), Place::Study(None) | Place::Home | Place::Space { page: SpacePage::Progress, .. });
		if !self.lesson_start.begin(key) {
			if from_study {
				self.ask_page.update(cx, |ask, cx| ask.restore_pending_lesson_drafts(cx));
			}
			return;
		}
		let Some(app) = self.app.clone() else {
			self.lesson_start.finish_ok();
			if from_study {
				self.ask_page.update(cx, |ask, cx| ask.clear_after_lesson_start(cx));
			}
			self.open_fixed_lesson(space, cx);
			return;
		};
		cx.notify();
		self._starting = bridge::run(
			cx,
			"start lesson",
			run_start(app, request),
			move |frame, result, cx| match result {
				Ok(Ok(started)) => {
					frame.lesson_start.finish_ok();
					frame.lesson_initial_attachments = attachments;
					if from_study {
						frame.ask_page.update(cx, |ask, cx| ask.clear_after_lesson_start(cx));
					}
					frame.open_started_lesson(started.space_id, started.chat_id.to_string(), started.initial_prompt, cx);
				}
				Ok(Err(why)) | Err(why) => {
					frame.lesson_start.finish_err(why.clone().into());
					frame.lesson_start_failed(space.as_ref(), why, cx);
				}
			},
		);
	}

	fn open_started_lesson(&mut self, space: Option<SharedString>, chat_id: String, initial_prompt: Option<String>, cx: &mut Context<Self>) {
		if chat_id.is_empty() {
			return;
		}
		self.lesson_space_hint = space;
		self.lesson_initial_prompt = initial_prompt;
		self.go(Place::SavedLesson(chat_id.into()), cx);
	}

	fn open_fixed_lesson(&mut self, space: Option<SharedString>, cx: &mut Context<Self>) {
		self.lesson_space_hint = space;
		self.go(Place::SavedLesson("chat_new".into()), cx);
	}

	fn lesson_start_failed(&mut self, space: Option<&SharedString>, why: String, cx: &mut Context<Self>) {
		eprintln!("[frame] couldn't start lesson: {why}");
		let words: SharedString = why.into();
		self.ask_page.update(cx, |ask, cx| ask.restore_pending_lesson_drafts(cx));
		// On Study and Mock Results, the page already renders the lesson-start error inline; avoid saying it twice.
		if matches!(*self.place.shown(), Place::Study(_) | Place::Mock { .. }) {
			cx.notify();
			return;
		}
		let space_color = space.and_then(|id| self.feed.read(cx).data().spaces.ready()?.iter().find(|s| &s.id == id)).map(|s| s.color_index);
		self.notify_notice(NoticeSpec { space_color, words, error: true, undo: None }, cx);
	}

	/// Makes `space` the active space, the one Study and `⌘N` start in, and saves it as
	/// `general.activeSpace`, so the next launch starts there too, as Tauri's does.
	pub(crate) fn set_active_space(&mut self, space: Option<SharedString>, cx: &mut Context<Self>) {
		if self.last_space == space {
			return;
		}
		self.last_space = space.clone();
		if let Some(app) = self.app.clone() {
			let patch = json!({ "activeSpace": space.as_deref().unwrap_or("none") });
			self._active_space_save = bridge::read(cx, "save-active-space", move || patch_general_now(&app, &patch), |_, result, _| {
				if let Err(why) = result.and_then(|saved| saved) {
					eprintln!("[frame] saving the active space failed: {why}");
				}
			});
		}
		cx.notify();
	}

	/// Opens Study scoped to `space`; when `filter_sidebar` is true (as from Progress's
	/// `"See all in Study"`), also pre-filters the Sessions sidebar to `space`.
	pub(crate) fn open_study_for_space(&mut self, space: SharedString, filter_sidebar: bool, cx: &mut Context<Self>) {
		self.set_active_space(Some(space.clone()), cx);
		self.ask_page.update(cx, |ask, cx| ask.scope_to_space(Some(space), filter_sidebar, cx));
		self.go(Place::Study(None), cx);
	}

	/// Opens Study pre-selected on `space` (used by `⌘N` with an active space and empty-space start).
	pub(crate) fn study_in(&mut self, space: SharedString, cx: &mut Context<Self>) {
		self.open_study_for_space(space, false, cx);
	}

	/// Opens Study pre-selected on `space` with the inline Quick check card open immediately.
	pub(crate) fn open_quick_check(&mut self, space: SharedString, cx: &mut Context<Self>) {
		self.set_active_space(Some(space.clone()), cx);
		self.go(Place::Study(None), cx);
		self.ask_page.update(cx, |ask, cx| ask.open_quick_check_for_space(space, cx));
	}
}

/// The window's place as the services are told it. Saved lessons report `/chat/<id>` so leaving a
/// lesson triggers `gs_services::vault::pass::lesson_left` automatically.
fn told(place: &Place) -> Option<WindowPage> {
	let (path, space) = route::path_of(place);
	Some(WindowPage { path, space_id: space.map(String::from) })
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn every_place_including_saved_lessons_reports_its_window_page() {
		assert_eq!(told(&Place::SavedLesson("chat_a".into())).map(|page| page.path).as_deref(), Some("/chat/chat_a"));
		assert_eq!(told(&Place::Home).map(|page| page.path).as_deref(), Some("/"));
	}
}
