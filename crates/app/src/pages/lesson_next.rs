//! What moves a lesson on when nothing waits to be answered: the go-ahead after a problem given
//! up, in the lesson's own words, and Start again after a first reply that never came.

use gpui_kit::SharedString;

use super::lesson::{Asking, LessonPage, Waits};
use super::lesson_state::Failed;
use crate::derive::ideas::{ChatFact, ChatProblem};
use crate::derive::lesson::{go_ahead, is_warm_up};
use crate::records::lesson::PendingQuestion;
use gs_core::contracts::chat::ChatKind;

/// The key that moves the lesson on when nothing waits to be answered.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum NextKey {
	/// The go-ahead after a problem given up, in the lesson's own words ("Continue", "Next
	/// problem"): the learner has read its solution.
	Go(SharedString),
	StartAgain,
}

impl NextKey {
	pub(crate) fn words(&self) -> SharedString {
		match self {
			NextKey::Go(words) => words.clone(),
			NextKey::StartAgain => "Start again".into(),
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

	/// Whether the page shows a reply that failed, which only a new reply gets the lesson past.
	pub(super) fn reply_failed(&self) -> bool {
		self.failure.as_ref().is_some_and(Failed::is_reply)
	}

	/// Puts the lesson's go-ahead in Your turn once the teacher has spoken, or takes it away.
	pub(super) fn refresh_go(&mut self) {
		let go = go_ahead(self.kind, self.plan_running, self.has_problem_list(), (self.after_give_up, self.homework.open_problem.is_some()));
		let free = self.teacher_spoke && !self.busy() && !self.reply_failed();
		if let Waits::Nothing(slot @ (None | Some(NextKey::Go(_)))) = &mut self.waits
			&& free
		{
			*slot = go.map(|words| NextKey::Go(words.into()));
		}
	}
}

pub(super) fn derive_waits(pending: Option<PendingQuestion>, unstarted: bool, teacher_spoke: bool, running: bool, has_failure: bool) -> Waits {
	if let Some(question) = pending {
		return Waits::Asking(Box::new(Asking::new(question)));
	}
	if running || has_failure || unstarted || teacher_spoke {
		return Waits::Nothing(None);
	}
	Waits::Nothing(Some(NextKey::StartAgain))
}
