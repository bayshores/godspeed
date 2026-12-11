//! Shared lesson start contract: one place that creates or reopens every
//! kind of lesson through `gs_services` with a single in-flight guard and error state.

use std::sync::Arc;

use gpui_kit::SharedString;
use gs_core::contracts::ideas::{IdeaOn, IdeaPick};
use gs_json::Json;
use gs_services::turns::deadline_lesson::{DeadlineLesson, deadline_lesson};
use gs_services::turns::files_lesson::files_lesson;
use gs_services::turns::lessons::{CreateLessonInput, LessonStart, create_lesson};

/// What `busy_on` holds while a typed-topic start runs.
pub(crate) const TYPED_START: &str = "typed";

/// What `busy_on` holds while a deadline's homework start runs, distinct from its Study key.
pub(crate) fn homework_start_id(deadline_id: &str) -> String {
	format!("homework {deadline_id}")
}

/// Every lesson start request the app can issue through `gs_services`.
pub(crate) enum LessonStartRequest {
	Typed {
		space_id: Option<SharedString>,
		title: String,
		picks: Vec<Json>,
	},
	Topics {
		space_id: Option<SharedString>,
		topic_ids: Vec<String>,
	},
	PathTopic {
		space_id: SharedString,
		topic_id: String,
	},
	Deadline {
		space_id: SharedString,
		deadline_id: SharedString,
		homework: bool,
	},
	Files {
		space_id: Option<SharedString>,
		file_ids: Vec<String>,
		deadline_id: Option<String>,
	},
	MockQuestion {
		space_id: SharedString,
		mock_id: String,
		question_id: String,
	},
}

impl LessonStartRequest {
	/// The guard key held in `busy_on` while this request is in flight.
	pub(crate) fn busy_key(&self) -> SharedString {
		match self {
			LessonStartRequest::Typed { .. } => TYPED_START.into(),
			LessonStartRequest::Topics { topic_ids, .. } => topic_ids.join(",").into(),
			LessonStartRequest::PathTopic { topic_id, .. } => topic_id.clone().into(),
			LessonStartRequest::Deadline { deadline_id, homework, .. } => {
				if *homework {
					homework_start_id(deadline_id).into()
				} else {
					deadline_id.clone()
				}
			}
			LessonStartRequest::Files { file_ids, .. } => file_ids.join(",").into(),
			LessonStartRequest::MockQuestion { question_id, .. } => question_id.clone().into(),
		}
	}

	/// The space associated with this request, if any.
	pub(crate) fn space_id(&self) -> Option<SharedString> {
		match self {
			LessonStartRequest::Typed { space_id, .. } | LessonStartRequest::Topics { space_id, .. } | LessonStartRequest::Files { space_id, .. } => space_id.clone(),
			LessonStartRequest::PathTopic { space_id, .. } | LessonStartRequest::Deadline { space_id, .. } | LessonStartRequest::MockQuestion { space_id, .. } => Some(space_id.clone()),
		}
	}
}

/// What a new chat sends first.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum FirstLine {
	/// Words the learner typed, or a start's own line, shown on the learner's side.
	Typed(String),
	/// A pick from Ideas, or a page key's start of a lesson, which the learner's side never shows.
	Idea(IdeaPick, IdeaOn),
}

impl FirstLine {
	pub(crate) fn is_empty(&self) -> bool {
		match self {
			FirstLine::Typed(words) => words.trim().is_empty(),
			FirstLine::Idea(..) => false,
		}
	}
}

/// The lesson created or reopened by `run_start`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct StartedLesson {
	pub(crate) space_id: Option<SharedString>,
	pub(crate) chat_id: SharedString,
	/// What a newly created lesson sends as its first turn; none when reopening.
	pub(crate) first_line: Option<FirstLine>,
}

/// Window-wide lesson-start guard and last failure message.
#[derive(Clone, Debug, Default)]
pub(crate) struct LessonStartState {
	pub(crate) busy_on: Option<SharedString>,
	pub(crate) error: Option<SharedString>,
	/// Monotonic change count so cached page models rebuild when busy or error changes.
	pub(crate) version: u64,
}

impl LessonStartState {
	/// Claims the in-flight guard for `key`, clearing any earlier error. Returns false while busy.
	pub(crate) fn begin(&mut self, key: SharedString) -> bool {
		if self.busy_on.is_some() {
			return false;
		}
		self.busy_on = Some(key);
		self.error = None;
		self.version += 1;
		true
	}

	/// Clears the in-flight guard and error after a successful start.
	pub(crate) fn finish_ok(&mut self) {
		self.busy_on = None;
		self.error = None;
		self.version += 1;
	}

	/// Clears the in-flight guard and stores `message` for the page to show.
	pub(crate) fn finish_err(&mut self, message: SharedString) {
		self.busy_on = None;
		self.error = Some(message);
		self.version += 1;
	}

	/// Clears the inline error once the learner edits or navigates away.
	pub(crate) fn clear_error(&mut self) {
		if self.error.take().is_some() {
			self.version += 1;
		}
	}
}

/// Runs `request` against `gs_services` off the UI thread and returns the created or continued lesson.
pub(crate) async fn run_start(app: Arc<gs_services::App>, request: LessonStartRequest) -> Result<StartedLesson, String> {
	match request {
		LessonStartRequest::Typed { space_id, title, picks } => {
			let sp = space_id.as_ref().map(|id| id.to_string());
			let start = LessonStart::typed(&app, sp.as_deref(), &title, picks).await?;
			let input = CreateLessonInput { space_id: sp, start, for_deadline: None };
			let created = gs_base::tasks::spawn_blocking("create typed lesson", move || create_lesson(&app, input))
				.await
				.map_err(|err| err.to_string())??;
			match created {
				Ok(made) => Ok(StartedLesson { space_id, chat_id: made.chat["id"].str_or_empty().to_owned().into(), first_line: Some(FirstLine::Typed(made.title)) }),
				Err(not_found) => Err(not_found.error.to_owned()),
			}
		}
		LessonStartRequest::Topics { space_id, topic_ids } => create_blocking(app, space_id, LessonStart::Topics(topic_ids)).await,
		LessonStartRequest::PathTopic { space_id, topic_id } => create_blocking(app, Some(space_id), LessonStart::PathTopic(topic_id)).await,
		LessonStartRequest::Deadline { space_id, deadline_id, homework } => {
			let (sp, dl) = (space_id.to_string(), deadline_id.to_string());
			let lesson = gs_base::tasks::spawn_blocking("start deadline lesson", move || deadline_lesson(&app, &sp, &dl, homework))
				.await
				.map_err(|err| err.to_string())??;
			let (chat_id, first_line) = deadline_chat_start(lesson?);
			Ok(StartedLesson { space_id: Some(space_id), chat_id: chat_id.into(), first_line })
		}
		LessonStartRequest::Files { space_id, file_ids, deadline_id } => {
			let sp = space_id.as_ref().map(|id| id.to_string());
			let outcome = gs_base::tasks::spawn_blocking("start files lesson", move || files_lesson(&app, sp.as_deref(), &file_ids, deadline_id.as_deref(), None))
				.await
				.map_err(|err| err.to_string())??;
			let (found_space, lesson) = outcome?;
			let (chat_id, first_line) = deadline_chat_start(lesson);
			Ok(StartedLesson { space_id: Some(found_space.into()), chat_id: chat_id.into(), first_line })
		}
		LessonStartRequest::MockQuestion { space_id, mock_id, question_id } => {
			create_blocking(app, Some(space_id), LessonStart::MockQuestion { mock_id, question_id }).await
		}
	}
}

async fn create_blocking(app: Arc<gs_services::App>, space_id: Option<SharedString>, start: LessonStart) -> Result<StartedLesson, String> {
	let sp = space_id.as_ref().map(|id| id.to_string());
	let input = CreateLessonInput { space_id: sp, start, for_deadline: None };
	let created = gs_base::tasks::spawn_blocking("create lesson", move || create_lesson(&app, input))
		.await
		.map_err(|err| err.to_string())??;
	match created {
		Ok(made) => Ok(StartedLesson { space_id, chat_id: made.chat["id"].str_or_empty().to_owned().into(), first_line: Some(FirstLine::Typed(made.title)) }),
		Err(not_found) => Err(not_found.error.to_owned()),
	}
}

/// A deadline's or a file's new lesson opens on the pick its key made, so the learner's side shows
/// no line the learner did not write.
fn deadline_chat_start(lesson: DeadlineLesson) -> (String, Option<FirstLine>) {
	match lesson {
		DeadlineLesson::New { chat_id, opening: (pick, on) } => (chat_id, Some(FirstLine::Idea(pick, on))),
		DeadlineLesson::Continued { chat_id, .. } => (chat_id, None),
	}
}

#[cfg(test)]
mod tests {
	use gs_json::json;

	use super::*;
	use crate::records::feed::tests::{RUNTIME, scratch_app};

	#[test]
	fn typed_start_works_with_and_without_a_space_and_deadlines_create_then_continue() {
		let (_scratch, app) = scratch_app();
		let no_space = RUNTIME
			.block_on(run_start(app.clone(), LessonStartRequest::Typed { space_id: None, title: "Bayes' rule".to_owned(), picks: Vec::new() }))
			.unwrap();
		assert_eq!(no_space.space_id, None);
		assert!(!no_space.chat_id.is_empty());
		assert_eq!(no_space.first_line, Some(FirstLine::Typed("Bayes' rule".to_owned())));

		let space_id: SharedString = app.stores.spaces.create_space(&json!({ "name": "Probability" })).unwrap()["id"].str_or_empty().to_owned().into();
		let in_space = RUNTIME
			.block_on(run_start(app.clone(), LessonStartRequest::Typed { space_id: Some(space_id.clone()), title: "Variance".to_owned(), picks: Vec::new() }))
			.unwrap();
		assert_eq!(in_space.space_id.as_ref(), Some(&space_id));
		assert_eq!(in_space.first_line, Some(FirstLine::Typed("Variance".to_owned())));

		let exam_id: SharedString = app.stores.spaces.add_deadline(&space_id, &json!({ "name": "Midterm 1", "kind": "exam", "date": "2099-05-01" })).unwrap()["id"].str_or_empty().to_owned().into();
		let first = RUNTIME
			.block_on(run_start(app.clone(), LessonStartRequest::Deadline { space_id: space_id.clone(), deadline_id: exam_id.clone(), homework: false }))
			.unwrap();
		assert_eq!(first.first_line, Some(FirstLine::Idea(IdeaPick::Study, IdeaOn::Deadline("Midterm 1".to_owned()))), "Study opens on its pick, not a line in the learner's name");
		let second = RUNTIME
			.block_on(run_start(app.clone(), LessonStartRequest::Deadline { space_id: space_id.clone(), deadline_id: exam_id, homework: false }))
			.unwrap();
		assert_eq!(second.chat_id, first.chat_id);
		assert_eq!(second.first_line, None);

		let hw_id: SharedString = app.stores.spaces.add_deadline(&space_id, &json!({ "name": "PS4", "kind": "homework", "date": "2099-05-02" })).unwrap()["id"].str_or_empty().to_owned().into();
		let hw = RUNTIME
			.block_on(run_start(app.clone(), LessonStartRequest::Deadline { space_id: space_id.clone(), deadline_id: hw_id, homework: true }))
			.unwrap();
		assert_eq!(hw.first_line, Some(FirstLine::Idea(IdeaPick::WorkOnIt, IdeaOn::Deadline("PS4".to_owned()))));

		let missing = RUNTIME.block_on(run_start(app, LessonStartRequest::Typed { space_id: Some("spc_missing".into()), title: "Sets".to_owned(), picks: Vec::new() }));
		assert_eq!(missing.unwrap_err(), "No such space");
	}

	#[test]
	fn start_state_guards_single_in_flight_request_and_tracks_errors() {
		let mut state = LessonStartState::default();
		assert!(state.begin(TYPED_START.into()));
		assert!(!state.begin("dl_1".into()), "second start while busy is rejected");
		state.finish_err("No such space".into());
		assert_eq!(state.busy_on, None);
		assert_eq!(state.error.as_deref(), Some("No such space"));
		assert!(state.begin(homework_start_id("dl_1").into()));
		assert_eq!(state.error, None, "new start clears earlier error");
		state.finish_ok();
		assert_eq!(state.busy_on, None);
	}
}
