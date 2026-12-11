//! What moves a lesson on when nothing waits to be answered: the next key, the go-ahead in the
//! lesson's own words, and what Your turn waits for after a record.

use gpui_kit::SharedString;

use super::lesson::{Asking, LessonPage, Waits};
use crate::derive::ideas::{ChatFact, ChatProblem};
use crate::derive::lesson::{DONE_FOR_TODAY, LAST_TOPIC, go_ahead, is_warm_up, stop_line};
use crate::records::lesson::{LessonStop, PendingQuestion, StopKind};
use crate::records::lesson_sheets::next_problem;
use gs_core::contracts::chat::ChatKind;

/// The key that moves the lesson on when nothing waits to be answered.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum NextKey {
	/// The go-ahead: keeps going from the stop `stop_of`, or with no stop asks for the next step,
	/// in the lesson's own words ("Continue", "Next problem", "Start problem 3").
	Continue { stop_of: Option<SharedString>, words: SharedString, line: Option<SharedString> },
	DoneForToday,
	StartAgain,
}

impl NextKey {
	pub(crate) fn words(&self) -> SharedString {
		match self {
			NextKey::Continue { words, .. } => words.clone(),
			NextKey::DoneForToday => DONE_FOR_TODAY.into(),
			NextKey::StartAgain => "Start again".into(),
		}
	}

	pub(crate) fn line(&self) -> Option<SharedString> {
		match self {
			NextKey::Continue { line, .. } => line.clone(),
			NextKey::DoneForToday => Some(LAST_TOPIC.into()),
			NextKey::StartAgain => None,
		}
	}
}

impl LessonPage {
	/// Whether the lesson works through a problem list: homework, or a lesson on files that has one.
	pub(crate) fn has_problem_list(&self) -> bool {
		self.kind == ChatKind::Homework || !self.homework.problem_list.is_empty()
	}

	/// The chat as Ideas aims at it: its title, open problem, running step and the picks it has.
	pub(crate) fn chat_fact(&self) -> ChatFact {
		let problem = self.homework.open_problem.as_ref().map(|problem| {
			let number = problem.number.clone();
			ChatProblem { warm_up: is_warm_up(number.as_deref(), self.has_problem_list()), number }
		});
		let step = self.current.filter(|_| self.plan_running).and_then(|at| self.plan_steps.get(at).cloned());
		ChatFact { title: self.title().clone(), problem, step, deadline: self.deadline_id.clone(), ideas: self.ideas.clone() }
	}

	/// Puts the lesson's go-ahead in Your turn: the words of a stop's key, a problem list's stop
	/// without its line, and with no stop a go-ahead once the teacher has spoken.
	pub(super) fn refresh_go(&mut self) {
		let problem_list = self.has_problem_list();
		let next_problem = next_problem(&self.homework.problem_list).map(|p| p.number.as_str());
		let go = go_ahead(self.kind, self.plan_running, (problem_list, next_problem), self.teacher_spoke, (self.posed_problem, self.homework.open_problem.is_some())).map(SharedString::from);
		let free = self.teacher_spoke && !self.busy() && self.failure.is_none();
		match &mut self.waits {
			Waits::Nothing(Some(NextKey::Continue { stop_of: Some(_), words, line })) => {
				*words = go.unwrap_or_else(|| "Continue".into());
				if problem_list {
					*line = None;
				}
			}
			Waits::Nothing(slot @ (None | Some(NextKey::Continue { stop_of: None, .. }))) if free => {
				*slot = go.map(|words| NextKey::Continue { stop_of: None, words, line: None });
			}
			_ => {}
		}
	}
}

pub(super) fn derive_waits(pending: Option<PendingQuestion>, stop: Option<LessonStop>, unstarted: bool, teacher_spoke: bool, running: bool, has_failure: bool) -> Waits {
	if let Some(question) = pending {
		return Waits::Asking(Box::new(Asking::new(question)));
	}
	if running {
		return Waits::Nothing(None);
	}
	if let Some(stop) = stop.filter(|s| !s.kept_going) {
		return match stop.kind {
			StopKind::End => Waits::Nothing(Some(NextKey::DoneForToday)),
			// Its words and line are the lesson's, which `refresh_go` sets.
			StopKind::Topic | StopKind::Problem => Waits::Nothing(Some(NextKey::Continue { stop_of: Some(stop.stop_of), words: "Continue".into(), line: stop.next_title.map(|title| stop_line(&title).into()) })),
		};
	}
	if has_failure {
		return Waits::Nothing(None);
	}
	if unstarted {
		return Waits::Nothing(None);
	}
	if !teacher_spoke {
		return Waits::Nothing(Some(NextKey::StartAgain));
	}
	Waits::Nothing(None)
}
