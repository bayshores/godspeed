//! Moving the window between places: a key's move, starting real lessons through `gs_services`, and
//! a page the teacher opens. Each move tells the services where the window is now, which triggers
//! `lesson_left` when leaving a saved lesson.

use gpui_kit::{App, Context, SharedString, Task, Window};
use gs_base::tasks;
use gs_json::json;
use gs_services::app::window_page::{WindowPage, set_window_page};

use super::Frame;
use crate::bridge;
use crate::kit::{bar_sheet, dialog};
use crate::kit::notice::NoticeSpec;
use crate::pages::ask::ask_draft_key;
use crate::pages::lesson::LessonPage;
use crate::pages::mock::MockPage;
use crate::pages::{Place, SpacePage};
use crate::records::Read;
use crate::records::lesson_start::{FirstLine, LessonStartRequest, run_start};
use crate::records::settings_page::patch_general_now;
use crate::route;
use crate::view_state::MOCK_LANGUAGE_KEY;

#[cfg(all(test, target_os = "macos"))]
std::thread_local! {
	static FIXED_STARTS: std::cell::RefCell<Vec<SharedString>> = const { std::cell::RefCell::new(Vec::new()) };
}

impl Frame {
	/// Opens at `place` with no change of page drawn, for a window that gets no frames to draw one
	/// in: the self-test's and the tests'.
	pub(crate) fn open_at(&mut self, place: Place, cx: &mut Context<Self>) {
		self.pending_space = None;
		self.opening = false;
		let place = self.or_start(place, cx);
		self.arrive(&place, cx);
		self.history.replace_current(place.clone());
		self.place.set_instant(place);
		self.sync_lesson_plan_right_column(cx);
		self.close_gone_file(cx);
		self.tell(cx);
	}

	/// Goes to `place`: the page there comes in with the look's page change.
	pub(crate) fn go(&mut self, place: Place, cx: &mut Context<Self>) {
		let place = self.or_start(place, cx);
		if self.history.current() != Some(&place) {
			self.history.push(place.clone());
		}
		self.travel(place, cx);
	}

	/// Where the window goes when it has nowhere else to be: where the start space lands, else the
	/// "+" page.
	pub(crate) fn start_place(&self, cx: &App) -> Place {
		self.start_space(cx).map_or(Place::NewSpace, |id| self.space_landing(&id, cx))
	}

	/// The space it was last in while that is open, else the first open space.
	pub(super) fn start_space(&self, cx: &App) -> Option<SharedString> {
		let first_open = || self.feed.read(cx).data().spaces.ready()?.iter().find(|space| !space.closed).map(|space| space.id.clone());
		self.last_space.clone().filter(|id| self.space_is_open(id, cx)).or_else(first_open)
	}

	/// Where opening the space `id` lands (`space_page::landing`): its one chat, or its page. Every
	/// way into a space asks this, but a key that names its page (the Progress menu item, the
	/// Graph's way back), and a move that needs the page itself (the Ask box, an open file, a mock).
	pub(crate) fn space_landing(&self, id: &SharedString, cx: &App) -> Place {
		self.feed.read(cx).data().space_landing(id, None)
	}

	/// Opens the space `id` where it lands.
	pub(crate) fn open_space(&mut self, id: &SharedString, cx: &mut Context<Self>) {
		let place = self.space_landing(id, cx);
		self.go(place, cx);
	}

	/// The "+" page stands only while no space is open; asked for while one is, it is the start
	/// place.
	fn or_start(&self, place: Place, cx: &App) -> Place {
		if place == Place::NewSpace { self.start_place(cx) } else { place }
	}

	/// Goes to the start place.
	pub(crate) fn go_start(&mut self, cx: &mut Context<Self>) {
		let place = self.start_place(cx);
		self.go(place, cx);
	}

	/// After the chat or mock `removed` left `space`, opens `space` while it is open, else the start
	/// space, where it lands without `removed`: the lists read before it went may still hold it.
	pub(crate) fn open_space_after_removing(&mut self, space: Option<SharedString>, removed: Option<&str>, cx: &mut Context<Self>) {
		let space = space.filter(|id| self.space_is_open(id, cx)).or_else(|| self.start_space(cx));
		let place = space.map_or(Place::NewSpace, |id| self.feed.read(cx).data().space_landing(&id, removed));
		self.go(place, cx);
		self.forget_removed(|id| Some(id) == removed, cx);
	}

	/// Takes a window that just opened to the start place once the launch settings, the spaces, and
	/// what the start space holds are read, so it never shows a place it would leave at once. A move
	/// the learner made first stands.
	pub(super) fn land(&mut self, cx: &mut Context<Self>) {
		let data = self.feed.read(cx).data();
		let spaces_read = !matches!(data.spaces, Read::Waiting { .. });
		let chats_read = !matches!(data.lessons, Read::Waiting { .. });
		// Where the start space lands depends on what it holds.
		let start_read = self.app.is_none() || (chats_read && self.start_space(cx).is_none_or(|id| self.space_page_ready(&id, cx)));
		if self.opening && self.booted && spaces_read && start_read {
			let place = self.start_place(cx);
			self.open_at(place, cx);
			cx.notify();
		}
	}

	/// Opens `space_id` once its page is ready, so the space's tab is in the bar and the place it
	/// lands drawn whole as the window arrives.
	pub(crate) fn open_when_space_ready(&mut self, space_id: SharedString, cx: &mut Context<Self>) {
		if self.app.is_none() || self.space_page_ready(&space_id, cx) {
			self.open_space(&space_id, cx);
		} else {
			self.pending_space = Some(space_id);
			cx.notify();
		}
	}

	/// Whether `Feed` already lists `id` among the currently open spaces.
	pub(super) fn space_is_open(&self, id: &SharedString, cx: &App) -> bool {
		self.feed.read(cx).data().spaces.ready().is_some_and(|spaces| spaces.iter().any(|space| &space.id == id && !space.closed))
	}

	/// Whether `id` is open and `Feed` has read its progress, or failed to. A new space is listed a
	/// moment before its progress is read, and its page has nothing to draw until then.
	pub(super) fn space_page_ready(&self, id: &SharedString, cx: &App) -> bool {
		let read = self.feed.read(cx).data().progress.get(id).is_some_and(|read| !matches!(read, Read::Waiting { .. }));
		read && self.space_is_open(id, cx)
	}

	/// Opens the saved chat `chat_id` for the learner, reopening its space first when it is closed so
	/// the space's tab and rails come back with the chat. Only the learner's own actions use this:
	/// Follow, Back and Forward never reopen a space. The chat already shown stays as it is, with the
	/// files waiting in its box.
	pub(crate) fn open_saved_chat(&mut self, chat_id: SharedString, window: &mut Window, cx: &mut Context<Self>) {
		if let Some(space_id) = self.lesson_space_id(&chat_id, cx)
			&& self.feed.read(cx).data().spaces.ready().is_some_and(|spaces| spaces.iter().any(|space| space.id == space_id && space.closed))
		{
			self.reopen_space(space_id, cx);
		}
		let place = Place::SavedLesson(chat_id);
		if *self.place.shown() == place {
			self.close_sidebar_over(window, cx);
		} else {
			self.go(place, cx);
		}
	}

	pub(super) fn travel(&mut self, place: Place, cx: &mut Context<Self>) {
		// A sidebar that lies over the page closes when the window goes anywhere.
		self.drop_sidebar_over(cx);
		// Any move, Back and Forward too, drops a space still waiting to open and the first place
		// still to come.
		self.pending_space = None;
		self.opening = false;
		let place = self.or_start(place, cx);
		let changing = place != *self.place.shown();
		if changing {
			self.note_graph_return(&place);
			self.lesson_start.clear_error();
		}
		let from_space = self.travel_space_for(self.place.shown(), cx);
		self.arrive(&place, cx);
		// A page reached before the list has its space open waits for a newer list before it
		// counts as gone: an older list would send it away.
		self.unlisted = None;
		if self.gone(&place, cx) {
			self.unlisted = self.feed.update(cx, |feed, cx| feed.reread_spaces(cx));
		}
		if changing {
			let to_space = self.travel_space_for(&place, cx);
			let open_spaces: Vec<crate::records::spaces::Space> = self.feed.read(cx).data().spaces.ready().into_iter().flatten().filter(|s| !s.closed).cloned().collect();
			let vs = self.view_state.state();
			// The space's Deadlines tab as the page last drawn for it showed it. A chat's own plan
			// or kept takeaways are left out on purpose: they can only hide the file, so the check
			// errs toward a file showing, which keeps the safe arrival that draws one page at a time.
			let has_deadlines = |id: &SharedString| self.models.progress.held(|key| key.3 == *id).is_some_and(|model| model.deadlines_have_something());
			let shows_file = |id: &SharedString| crate::kit::one_window::right_switcher::shows_right_file(vs.right_tab(id), vs.open_right_file(id).is_some(), has_deadlines(id));
			let right_file_open = from_space.as_ref().is_some_and(shows_file) && to_space.as_ref().is_some_and(shows_file);
			self.place.travel_to(place, &open_spaces, from_space.as_deref(), to_space.as_deref(), right_file_open, cx);
			if from_space != to_space {
				self.drop_untouched_spaces(cx);
			}
			self.sync_lesson_plan_right_column(cx);
			self.close_gone_file(cx);
			self.follow_on_navigate();
			self.reload_activity(cx);
			self.tell(cx);
		} else {
			self.sync_lesson_plan_right_column(cx);
		}
		cx.notify();
	}

	/// Whether the shown page's space is gone, a deadline's page once the list has its space closed.
	/// A page the window reached before the list had its space open counts as gone only once a newer
	/// read of the spaces has landed.
	pub(super) fn shown_gone(&self, cx: &App) -> bool {
		let awaiting = self.unlisted.is_some_and(|read| self.feed.read(cx).spaces_landed() < read);
		(self.gone(self.place.shown(), cx) || self.shown_closed_space(cx).is_some()) && !awaiting
	}

	/// The open space the page shown belongs to: a space's own pages, a chat's space, a deadline's.
	/// A space counts as open until the read of the spaces says it is not.
	pub(super) fn shown_space(&self, cx: &App) -> Option<SharedString> {
		let (space, gone) = match self.place.shown() {
			Place::SavedLesson(id) => self.lesson_space_id(id, cx).map(|space| (self.gone(&Place::Space { id: space.clone(), page: SpacePage::Progress }, cx), space)),
			Place::Deadline(_) => self.deadline_detail.read(cx).detail().map(|detail| (self.gone(&Place::Space { id: detail.space_id.clone(), page: SpacePage::Progress }, cx), detail.space_id.clone())),
			place => place.space().map(|space| (self.shown_gone(cx), space.clone())),
		}
		.map(|(gone, space)| (space, gone))?;
		(!gone).then_some(space)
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
				self.lesson_plan_active = (None, None, false);
				if let Some((id, draft)) = self.lesson.update(cx, LessonPage::leave_chat) {
					self.save_lesson_draft(id, draft);
				}
				if !matches!(next, Place::SavedLesson(_) | Place::Space { page: SpacePage::Progress, .. }) {
					self.files.update(cx, |files, _| files.leave());
				}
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
			Place::Space { page: SpacePage::Graph, .. } | Place::Graph => self.leave_graph_place(next, cx),
			Place::Deadline(_) => self.deadline_detail.update(cx, |detail, _| detail.leave_detail()),
			Place::Space { page: SpacePage::Progress, .. } => {
				self.ask_page.update(cx, |ask, cx| ask.set_inline_file(None, cx));
				if !matches!(next, Place::SavedLesson(_)) {
					self.files.update(cx, |files, _| files.leave());
				}
				if let Some(space) = self.progress.update(cx, |p, _| p.leave_page()) {
					self.close_right_file(space, false, cx);
				}
				if !matches!(next, Place::Space { page: SpacePage::Progress, .. }) {
					self.ask_page.update(cx, crate::pages::ask::AskPage::leave_ask);
				}
			}
			Place::Settings => self.settings.update(cx, crate::pages::settings::SettingsPage::leave_settings),
			_ => {}
		}
	}

	/// What a page needs as it is reached: the keys for the frame, then a space's page its space,
	/// and a lesson its record load and live stream.
	fn arrive(&mut self, place: &Place, cx: &mut Context<Self>) {
		self.magnifier = crate::magnifier::UNMAGNIFIED;
		let skip_focus = std::mem::take(&mut self.skip_arrive_focus);
		let new_space = self.new_space.take().is_some_and(|new| matches!(place, Place::Space { id, page: SpacePage::Progress } if *id == new));
		if new_space {
			// The learner pressed "+" to type: the Ask box takes the keys.
			let (ask, window) = (self.ask_page.clone(), self.window);
			cx.defer(move |cx| {
				window.update(cx, |_, window, cx| ask.update(cx, |ask, cx| ask.focus_field(window, cx))).unwrap_or_default();
			});
		// A sheet under its key, or a dialog, keeps the keys while the page behind it moves.
		} else if !skip_focus && !bar_sheet::any_open(cx) {
			let (focus, window) = (self.focus.clone(), self.window);
			cx.defer(move |cx| {
				// An error means the window has closed, and nothing is left to focus.
				window
					.update(cx, |_, window, cx| {
						if !dialog::has_keys(window, cx) {
							window.focus(&focus, cx);
						}
					})
					.unwrap_or_default();
			});
		}
		self.leave_previous(place, cx);
		match place {
			Place::Space { id, page } => {
				self.set_active_space(Some(id.clone()), cx);
				// Words slide only from one space's page to another's.
				let slide = *page == SpacePage::Progress && matches!(self.place.shown(), Place::Space { page: SpacePage::Progress, .. });
				let arriving = self.place.shown() != place;
				self.progress.update(cx, |progress, _| {
					progress.open(id);
					if arriving {
						progress.arrive(slide);
					}
				});
				if *page == SpacePage::Progress {
					self.feed.update(cx, |feed, cx| feed.ensure_agent_models(cx));
					let saved = self.lesson_draft(&ask_draft_key());
					let open_file = self.view_state.state().open_right_file(id).cloned();
					let inline_file = open_file.as_ref().map(|open| (open.file_id.clone(), self.space_file_name(id, &open.file_id, cx)));
					if let Some(open) = open_file {
						self.files.update(cx, |files, cx| files.preview_space_file_at(id, open.file_id, open.page, cx));
					}
					self.ask_page.update(cx, |ask, cx| {
						ask.set_inline_file(inline_file, cx);
						ask.open_place(saved, Some(id.clone()), cx);
					});
					self.sync_ambient_sky(Some(id.clone()), cx);
				} else if *page == SpacePage::Graph {
					self.graph.update(cx, |graph, cx| graph.open_scope(Some(id.clone()), cx));
				}
			}
			Place::Graph => {
				self.graph.update(cx, |graph, cx| graph.open_scope(None, cx));
			}
			Place::Mock { space, mock } => {
				self.sync_ambient_sky(None, cx);
				self.set_active_space(Some(space.clone()), cx);
				let language = self.view_state.state().kept(MOCK_LANGUAGE_KEY);
				self.mock.update(cx, |page, cx| page.open(space.clone(), mock.clone(), language, cx));
			}
			Place::Plugin { space, plugin } => {
				self.sync_ambient_sky(None, cx);
				self.set_active_space(Some(space.clone()), cx);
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
				self.sync_ambient_sky(None, cx);
				self.deadline_detail.update(cx, |detail, cx| detail.open_deadline(id, cx));
			}
			Place::Settings => {
				self.sync_ambient_sky(None, cx);
				self.settings.update(cx, crate::pages::settings::SettingsPage::open);
			}
			Place::SavedLesson(chat_id) => self.arrive_saved_lesson(chat_id, cx),
			Place::NewSpace => {
				self.sync_ambient_sky(None, cx);
				// Arriving anew tries once more after a failed try; the feed's changes do not.
				self.add_space_failed = false;
				self.make_space_if_none(cx);
			}
			_ => {
				self.sync_ambient_sky(None, cx);
			}
		}
	}

	fn arrive_saved_lesson(&mut self, chat_id: &SharedString, cx: &mut Context<Self>) {
		self.feed.update(cx, |feed, cx| feed.ensure_agent_models(cx));
		if self.lesson.read(cx).chat_id.as_ref().is_some_and(|prev| prev != chat_id)
			&& let Some((prev_id, prev_draft)) = self.lesson.update(cx, |lesson, cx| lesson.take_current_draft(cx))
		{
			self.save_lesson_draft(prev_id, prev_draft);
		}
		let hint = self.lesson_space_hint.take();
		let ambient_space = hint.clone().or_else(|| self.lesson_space_id(chat_id, cx));
		let first_line = self.lesson_first_line.take();
		let drafts = std::mem::take(&mut self.lesson_initial_drafts);
		let view = self.view_state.state();
		self.lesson.update(cx, |lesson, cx| lesson.open_chat(chat_id.clone(), hint, first_line, drafts, view, cx));
		if let Some(sp_id) = ambient_space.clone() {
			// A chat in a space is in that space, as its page is: the window starts there next.
			self.set_active_space(Some(sp_id.clone()), cx);
			self.progress.update(cx, |progress, _| progress.open(&sp_id));
			if let Some(open) = self.view_state.state().open_right_file(&sp_id).cloned() {
				self.files.update(cx, |files, cx| files.preview_space_file_at(&sp_id, open.file_id, open.page, cx));
			}
		}
		self.sync_ambient_sky(ambient_space.filter(|id| !self.gone(&Place::Space { id: id.clone(), page: SpacePage::Progress }, cx)), cx);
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

	/// Clears any inline lesson-start error once the learner edits the Ask box.
	pub(crate) fn clear_lesson_start_error(&mut self, cx: &mut Context<Self>) {
		if self.lesson_start.error.is_some() {
			self.lesson_start.clear_error();
			cx.notify();
		}
	}

	/// A topic typed on Study (or tests): creates a real lesson through `gs_services` and opens it.
	pub(crate) fn study_topic(&mut self, space: Option<SharedString>, topic: String, cx: &mut Context<Self>) {
		if topic.trim().is_empty() {
			return;
		}
		let req = LessonStartRequest::Typed { space_id: space, title: topic, picks: Vec::new() };
		self.dispatch_lesson_start(req, Vec::new(), cx);
	}

	/// Starts a real lesson on one or more topic ids in `space`.
	pub(crate) fn start_topics_lesson(&mut self, space: Option<SharedString>, topics: Vec<String>, cx: &mut Context<Self>) {
		self.dispatch_lesson_start(LessonStartRequest::Topics { space_id: space, topic_ids: topics }, Vec::new(), cx);
	}

	/// Starts a real lesson focused on a single picked fact (`id`, `name`, `statement`).
	pub(crate) fn start_fact_lesson(&mut self, space: Option<SharedString>, fact: (String, String, String), cx: &mut Context<Self>) {
		let (id, name, statement) = fact;
		let pick = json!({ "id": id, "name": name, "statement": statement });
		let req = LessonStartRequest::Typed { space_id: space, title: String::new(), picks: vec![pick] };
		self.dispatch_lesson_start(req, Vec::new(), cx);
	}

	/// Starts a real lesson on a path topic in `space`.
	pub(crate) fn start_path_lesson(&mut self, space: SharedString, topic_id: String, cx: &mut Context<Self>) {
		self.dispatch_lesson_start(LessonStartRequest::PathTopic { space_id: space, topic_id }, Vec::new(), cx);
	}

	/// Starts or continues a deadline's Study or Work on lesson in `space`.
	pub(crate) fn start_deadline_lesson(&mut self, space: SharedString, deadline_id: SharedString, homework: bool, cx: &mut Context<Self>) {
		self.dispatch_lesson_start(LessonStartRequest::Deadline { space_id: space, deadline_id, homework }, Vec::new(), cx);
	}

	/// Starts or continues a lesson on files in `space`.
	pub(crate) fn start_files_lesson(&mut self, space: Option<SharedString>, file_ids: Vec<String>, deadline_id: Option<String>, cx: &mut Context<Self>) {
		self.dispatch_lesson_start(LessonStartRequest::Files { space_id: space, file_ids, deadline_id }, Vec::new(), cx);
	}

	/// Starts a review lesson on one question of a graded mock in `space`.
	pub(crate) fn start_mock_review_lesson(&mut self, space: SharedString, mock_id: String, question_id: String, cx: &mut Context<Self>) {
		self.dispatch_lesson_start(LessonStartRequest::MockQuestion { space_id: space, mock_id, question_id }, Vec::new(), cx);
	}

	fn dispatch_lesson_start(
		&mut self,
		request: LessonStartRequest,
		drafts: Vec<crate::writing::attachments::DraftAttachment>,
		cx: &mut Context<Self>,
	) {
		let key = request.busy_key();
		let space = request.space_id();
		if !self.lesson_start.begin(key) {
			return;
		}
		let Some(app) = self.app.clone() else {
			#[cfg(all(test, target_os = "macos"))]
			FIXED_STARTS.with_borrow_mut(|starts| starts.push(request.busy_key()));
			self.lesson_start.finish_ok();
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
					frame.lesson_initial_drafts = drafts;
					frame.open_started_lesson(started.space_id, started.chat_id.to_string(), started.first_line, cx);
				}
				Ok(Err(why)) | Err(why) => {
					frame.lesson_start.finish_err(why.clone().into());
					frame.lesson_start_failed(space.as_ref(), why, cx);
				}
			},
		);
	}

	/// Test helper: the guard key of each lesson a window with no services started since the last
	/// call, so a test sees which lesson a key asked for.
	#[cfg(all(test, target_os = "macos"))]
	pub(crate) fn take_fixed_starts() -> Vec<SharedString> {
		FIXED_STARTS.take()
	}

	/// Test helper: leaves `why` as the last lesson start's failure, as a start that failed does.
	#[cfg(all(test, target_os = "macos"))]
	pub(crate) fn fail_lesson_start_fixture(&mut self, why: &str, cx: &mut Context<Self>) {
		self.lesson_start.finish_err(why.to_owned().into());
		cx.notify();
	}

	/// Navigates to a newly created chat on `LessonPage` and hands it its Turn 1 prompt and files.
	pub(crate) fn open_started_chat(
		&mut self,
		space: Option<SharedString>,
		chat_id: String,
		first_line: Option<FirstLine>,
		drafts: Vec<crate::writing::attachments::DraftAttachment>,
		cx: &mut Context<Self>,
	) {
		if chat_id.is_empty() {
			return;
		}
		self.lesson_initial_drafts = drafts;
		self.open_started_lesson(space, chat_id, first_line, cx);
	}

	fn open_started_lesson(&mut self, space: Option<SharedString>, chat_id: String, first_line: Option<FirstLine>, cx: &mut Context<Self>) {
		if chat_id.is_empty() {
			return;
		}
		self.lesson_space_hint = space;
		self.lesson_first_line = first_line;
		self.go(Place::SavedLesson(chat_id.into()), cx);
	}

	fn open_fixed_lesson(&mut self, space: Option<SharedString>, cx: &mut Context<Self>) {
		self.lesson_space_hint = space;
		self.go(Place::SavedLesson("chat_new".into()), cx);
	}

	fn lesson_start_failed(&mut self, space: Option<&SharedString>, why: String, cx: &mut Context<Self>) {
		eprintln!("[frame] couldn't start lesson: {why}");
		let words: SharedString = why.into();
		// A space's page and Mock Results already show the lesson-start error inline; avoid saying it twice.
		if matches!(*self.place.shown(), Place::Space { page: SpacePage::Progress, .. } | Place::Mock { .. }) {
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

	/// Opens the inline Quick check card in place on `space`'s page.
	pub(crate) fn open_quick_check(&mut self, space: SharedString, cx: &mut Context<Self>) {
		self.set_active_space(Some(space.clone()), cx);
		self.ask_page.update(cx, |ask, cx| ask.open_quick_check_for_space(space, cx));
		cx.notify();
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
		assert_eq!(told(&Place::NewSpace).map(|page| page.path).as_deref(), Some("/"));
	}

	#[cfg(target_os = "macos")]
	#[test]
	fn open_at_clears_a_pending_space_so_feed_updates_do_not_hijack_it() {
		use gpui_kit::{AppContext as _, px, size};
		use std::time::Duration;

		let (_scratch, app) = crate::records::feed::tests::scratch_app();
		let made_space = gs_services::spaces::add_new_space(&app).unwrap();
		let space_id: SharedString = made_space["id"].str_or_empty().to_owned().into();
		assert!(!space_id.is_empty(), "created space must have an id");

		let mut cx = crate::headless::context();
		cx.allow_parking();
		let (_window, frame) = crate::headless::open(&mut cx, size(px(1440.), px(900.)), |window, cx| cx.new(|cx| Frame::new(app, window, cx)));

		let target = Place::SavedLesson("chat_kept".into());
		cx.update(|cx| {
			frame.update(cx, |frame, cx| {
				frame.open_when_space_ready(space_id.clone(), cx);
				assert_eq!(frame.pending_space.as_ref(), Some(&space_id), "space should be pending before Feed reads it");
				frame.open_at(target.clone(), cx);
				assert!(frame.pending_space.is_none(), "open_at must clear pending_space");
				assert_eq!(frame.place.shown(), &target);
			});
		});

		let mut ready = false;
		for _ in 0..200 {
			cx.background_executor.advance_clock(Duration::from_millis(20));
			cx.run_until_parked();
			if cx.update(|cx| frame.read(cx).space_page_ready(&space_id, cx)) {
				ready = true;
				break;
			}
			std::thread::sleep(Duration::from_millis(10));
		}
		assert!(ready, "Feed should finish reading the newly created space");
		cx.run_until_parked();
		assert_eq!(cx.update(|cx| frame.read(cx).place.shown().clone()), target, "a subsequent Feed update must not hijack open_at");
	}
}
