//! Moving the window between places: a key's move, Back and Forward through the places visited,
//! starting real lessons through `gs_services`, and a page the teacher opens. Each move tells the
//! services where the window is now, which triggers `lesson_left` when leaving a saved lesson.

use gpui_kit::{App, Context, SharedString, Task};
use gs_base::tasks;
use gs_json::{Json, json};
use gs_services::app::window_page::{WindowPage, set_window_page};
use gs_services::turns::deadline_lesson::{DeadlineLesson, deadline_lesson};
use gs_services::turns::files_lesson::files_lesson;
use gs_services::turns::lessons::{CreateLessonInput, LessonStart, create_lesson};

use super::Frame;
use crate::bridge;
use crate::kit::notice::NoticeSpec;
use crate::motion::swap::Swap;
use crate::pages::{Place, SpacePage};
use crate::pages::ask::ask_draft_key;
use crate::pages::lesson::LessonPage;
use crate::records::Read;
use crate::route;

impl Frame {
	/// Opens at `place` with no change of page drawn, for a window that gets no frames to draw one
	/// in: the self-test's and the tests'.
	pub(crate) fn open_at(&mut self, place: Place, cx: &mut Context<Self>) {
		self.arrive(&place, cx);
		self.history.replace_current(place.clone());
		self.place = Swap::new(place);
		self.tell(cx);
	}

	/// Goes to `place`: the page there comes in with the look's page change, and the navigation
	/// slid in over a narrow page slides away.
	pub(crate) fn go(&mut self, place: Place, cx: &mut Context<Self>) {
		self.nav_out = false;
		if self.history.current() != Some(&place) {
			self.history.push(place.clone());
		}
		self.travel(place, cx);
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
		self.arrive(&place, cx);
		if place != *self.place.shown() {
			self.place.swap_to(place, cx);
			self.tell(cx);
		}
		cx.notify();
	}

	/// A place in a space that is no longer open, once the spaces are read.
	pub(super) fn gone(&self, place: &Place, cx: &App) -> bool {
		match (place.space(), &self.feed.read(cx).data().spaces) {
			(Some(id), Read::Ready(spaces)) => !spaces.iter().any(|space| &space.id == id && !space.closed),
			_ => false,
		}
	}

	/// What a page needs as it is reached: the keys for the frame, then a space's page its space,
	/// Home its field's keys once Home is drawn, and a lesson its record load and live stream.
	fn arrive(&mut self, place: &Place, cx: &mut Context<Self>) {
		self.magnifier = crate::magnifier::UNMAGNIFIED;
		self.field_waits = *place == Place::Home;
		let (focus, window) = (self.focus.clone(), self.window);
		cx.defer(move |cx| {
			// An error means the window has closed, and nothing is left to focus.
			window.update(cx, |_, window, cx| window.focus(&focus, cx)).unwrap_or_default();
		});
		if matches!(self.place.shown(), Place::SavedLesson(_)) && self.place.shown() != place {
			self.lesson.update(cx, LessonPage::leave_chat);
		}
		if matches!(self.place.shown(), Place::CheatSheet(_)) && self.place.shown() != place {
			self.cheat_sheet.update(cx, |sheet, _| sheet.leave_sheet());
		}
		if matches!(self.place.shown(), Place::Space { page: SpacePage::Graph, .. } | Place::NoSpace(SpacePage::Graph)) && self.place.shown() != place {
			self.graph.update(cx, |graph, _| graph.leave_graph());
		}
		match place {
			Place::Space { id, page } => {
				self.last_space = Some(id.clone());
				self.progress.update(cx, |progress, _| progress.open(id));
				if *page == SpacePage::Graph {
					self.graph.update(cx, |graph, cx| graph.open_scope(Some(id.clone()), cx));
				}
			}
			Place::NoSpace(SpacePage::Graph) => {
				self.graph.update(cx, |graph, cx| graph.open_scope(None, cx));
			}
			Place::Ask(chat_id) => {
				let saved = self.lesson_draft(&ask_draft_key(chat_id.as_ref()));
				self.ask_page.update(cx, |ask, cx| ask.open_place(chat_id.clone(), saved, cx));
			}
			Place::CheatSheet(deadline_id) => {
				self.cheat_sheet.update(cx, |sheet, cx| sheet.open_deadline(deadline_id.clone(), cx));
			}
			Place::SavedLesson(chat_id) => {
				let hint = self.lesson_space_hint.take();
				let prompt = self.lesson_initial_prompt.take();
				let saved = self.lesson_draft(chat_id);
				self.lesson.update(cx, |lesson, cx| lesson.open_chat(chat_id.clone(), hint, prompt, saved, cx));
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

	/// An entry of what the teacher did: one marked `open` takes the window to its page.
	pub(super) fn opened(&mut self, entry: &Json, cx: &mut Context<Self>) {
		if entry["open"].truthy() {
			self.go(route::place_of(entry["page"].str_or_empty(), entry["spaceId"].as_str()), cx);
		}
	}

	/// A topic typed on Home: creates a real lesson through `gs_services` and opens it.
	pub(crate) fn study_topic(&mut self, space: Option<SharedString>, topic: String, cx: &mut Context<Self>) {
		if topic.trim().is_empty() {
			return;
		}
		let Some(app) = self.app.clone() else {
			self.open_fixed_lesson(space, cx);
			return;
		};
		let sp = space.as_ref().map(|s| s.to_string());
		self._starting = bridge::run(
			cx,
			"create-typed-lesson",
			async move {
				let start = LessonStart::typed(&app, sp.as_deref(), &topic, Vec::new()).await?;
				let input = CreateLessonInput { space_id: sp, start, for_deadline: None };
				match create_lesson(&app, input)? {
					Ok(created) => Ok((created.chat["id"].str_or_empty().to_owned(), created.title)),
					Err(not_found) => Err(not_found.error.to_owned()),
				}
			},
			move |frame, result, cx| match result {
				Ok(Ok((chat_id, title))) => frame.open_started_lesson(space, chat_id, Some(title), cx),
				Ok(Err(why)) | Err(why) => frame.lesson_start_failed(space.as_ref(), why, cx),
			},
		);
	}

	/// Starts a real lesson on one or more topic ids in `space`.
	pub(crate) fn start_topics_lesson(&mut self, space: Option<SharedString>, topics: Vec<String>, cx: &mut Context<Self>) {
		self.start_created(space, LessonStart::Topics(topics), cx);
	}

	/// Starts a real lesson focused on a single picked fact (`id`, `name`, `statement`).
	pub(crate) fn start_fact_lesson(&mut self, space: Option<SharedString>, fact: (String, String, String), cx: &mut Context<Self>) {
		let (id, name, statement) = fact;
		let pick = json!({ "id": id, "name": name, "statement": statement });
		self.start_created(space, LessonStart::Typed { title: String::new(), picks: vec![pick], nearest: Vec::new() }, cx);
	}

	/// Starts a real lesson on a path topic in `space`.
	pub(crate) fn start_path_lesson(&mut self, space: SharedString, topic_id: String, cx: &mut Context<Self>) {
		self.start_created(Some(space), LessonStart::PathTopic(topic_id), cx);
	}

	/// Starts or continues a deadline's Study or Work on lesson in `space`.
	pub(crate) fn start_deadline_lesson(&mut self, space: SharedString, deadline_id: SharedString, homework: bool, cx: &mut Context<Self>) {
		let Some(app) = self.app.clone() else {
			self.open_fixed_lesson(Some(space), cx);
			return;
		};
		let (sp, dl) = (space.to_string(), deadline_id.to_string());
		self._starting = bridge::read(
			cx,
			"deadline-lesson",
			move || deadline_lesson(&app, &sp, &dl, homework),
			move |frame, result, cx| match result {
				Ok(Ok(Ok(lesson))) => {
					let (chat_id, prompt) = deadline_chat_start(lesson);
					frame.open_started_lesson(Some(space), chat_id, prompt, cx);
				}
				Ok(Ok(Err(why))) | Ok(Err(why)) | Err(why) => frame.lesson_start_failed(Some(&space), why, cx),
			},
		);
	}

	/// Starts or continues a lesson on files in `space`.
	#[cfg_attr(not(all(test, target_os = "macos")), expect(dead_code, reason = "wired by the Files tab next; tested by live lesson integration tests"))]
	pub(crate) fn start_files_lesson(&mut self, space: Option<SharedString>, file_ids: Vec<String>, deadline_id: Option<String>, cx: &mut Context<Self>) {
		let Some(app) = self.app.clone() else {
			self.open_fixed_lesson(space, cx);
			return;
		};
		let sp = space.as_ref().map(|s| s.to_string());
		self._starting = bridge::read(
			cx,
			"files-lesson",
			move || files_lesson(&app, sp.as_deref(), &file_ids, deadline_id.as_deref(), None),
			move |frame, result, cx| match result {
				Ok(Ok(Ok((found_space, lesson)))) => {
					let (chat_id, prompt) = deadline_chat_start(lesson);
					frame.open_started_lesson(Some(found_space.into()), chat_id, prompt, cx);
				}
				Ok(Ok(Err(why))) | Ok(Err(why)) | Err(why) => frame.lesson_start_failed(space.as_ref(), why, cx),
			},
		);
	}

	fn start_created(&mut self, space: Option<SharedString>, start: LessonStart, cx: &mut Context<Self>) {
		let Some(app) = self.app.clone() else {
			self.open_fixed_lesson(space, cx);
			return;
		};
		let input = CreateLessonInput { space_id: space.as_ref().map(|s| s.to_string()), start, for_deadline: None };
		self._starting = bridge::read(
			cx,
			"create-lesson",
			move || create_lesson(&app, input),
			move |frame, result, cx| match result {
				Ok(Ok(Ok(created))) => {
					let chat_id = created.chat["id"].str_or_empty().to_owned();
					frame.open_started_lesson(space, chat_id, Some(created.title), cx);
				}
				Ok(Ok(Err(not_found))) => frame.lesson_start_failed(space.as_ref(), not_found.error.to_owned(), cx),
				Ok(Err(why)) | Err(why) => frame.lesson_start_failed(space.as_ref(), why, cx),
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
		let space_color = space.and_then(|id| self.feed.read(cx).data().spaces.ready()?.iter().find(|s| &s.id == id)).map(|s| s.color_index);
		self.notify_notice(NoticeSpec { space_color, words: why.into(), error: true, undo: None }, cx);
	}

	/// "Study something new" on a space's page: Home opens with that space in its box's chip, and
	/// the box takes the keys, so there is one place to type a new topic.
	pub(crate) fn study_in(&mut self, space: SharedString, cx: &mut Context<Self>) {
		self.home.update(cx, |home, cx| home.choose(space, cx));
		self.go(Place::Home, cx);
	}
}

fn deadline_chat_start(lesson: DeadlineLesson) -> (String, Option<String>) {
	match lesson {
		DeadlineLesson::New { chat_id, title } => (chat_id, Some(title)),
		DeadlineLesson::Continued { chat_id, .. } => (chat_id, None),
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
