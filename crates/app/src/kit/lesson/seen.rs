//! What the lesson page shows this frame, read from `LessonPage` once, and the plan and turn
//! drawn from it.

use std::collections::HashMap;
use std::rc::Rc;

use gpui_kit::{App, Entity, Pixels, ScrollHandle, SharedString};
use gs_services::app::agent_models::Model;

use super::plan::{PlanAt, ProblemsAt};
use super::turn::TurnParts;
use crate::motion::moment::Moment;
use crate::pages::lesson::{Block, LessonModel, LessonPage, Waits, Work};
use crate::pages::lesson_next::NextKey;
use crate::pages::lesson_state::BoxView;
use crate::records::lesson::StepJump;
use crate::records::lesson_sheets::{EndNotesData, OpenProblem, ProblemListItem};
use crate::writing::WritingBox;

/// What the lesson page shows this frame, taken from `LessonPage` in one read.
pub(crate) struct LessonSeen {
	pub(crate) blocks: Rc<Vec<Block>>,
	pub(crate) waits: Waits,
	pub(crate) work: Option<Work>,
	pub(crate) steps: Vec<SharedString>,
	pub(crate) plan_steps: Vec<SharedString>,
	pub(crate) plan_jumps: Vec<Option<StepJump>>,
	pub(crate) plan_links: Vec<(usize, usize)>,
	pub(crate) plan_visited: Vec<bool>,
	pub(crate) plan_done: usize,
	pub(crate) plan_current: Option<usize>,
	pub(crate) plan_lit: Option<(usize, Moment)>,
	pub(crate) plan_open: bool,
	/// The problem list, when the lesson works through one, and why no problem can open yet.
	pub(crate) problem_list: Option<Vec<ProblemListItem>>,
	pub(crate) problem_blocked: Option<&'static str>,
	pub(crate) failure: Option<SharedString>,
	pub(crate) folded: bool,
	pub(crate) printed: bool,
	pub(crate) open_problem: Option<OpenProblem>,
	/// The open problem is a printed page, which takes the widest side card.
	pub(crate) has_printed_problem: bool,
	pub(crate) problem_folded: bool,
	pub(crate) problem_picked: Vec<usize>,
	pub(crate) problem_walked: Option<usize>,
	pub(crate) problem_scroll: ScrollHandle,
	pub(crate) end_notes: Option<EndNotesData>,
	pub(crate) end_notes_arrived: Option<Moment>,
	pub(crate) in_turn_id: Option<SharedString>,
	pub(crate) filed_moments: HashMap<SharedString, Moment>,
	pub(crate) scrolled_up: bool,
	pub(crate) column: ScrollHandle,
	pub(crate) turn_scroll: ScrollHandle,
	pub(crate) writing: Entity<WritingBox>,
	pub(crate) view: BoxView,
	pub(crate) models: Vec<Model>,
	pub(crate) chat_model: Option<SharedString>,
	pub(crate) chat_effort: Option<SharedString>,
}

impl LessonSeen {
	pub(crate) fn of(model: &LessonModel, cx: &App) -> Self {
		let page = model.page.read(cx);
		Self {
			blocks: Rc::clone(&page.blocks),
			waits: page.waits.clone(),
			work: page.work.clone(),
			steps: page.steps.clone(),
			plan_steps: page.plan_steps.clone(),
			plan_jumps: page.plan_jumps.clone(),
			plan_links: page.plan_links.clone(),
			plan_visited: page.plan_visited.clone(),
			plan_done: page.done,
			plan_current: page.current,
			plan_lit: page.lit,
			plan_open: page.plan_open,
			problem_list: page.has_problem_list().then(|| page.homework.problem_list.clone()),
			problem_blocked: page.problem_blocked(),
			failure: page.failure.clone(),
			folded: page.folded,
			printed: page.printed,
			open_problem: page.homework.open_problem.clone(),
			has_printed_problem: page.homework.has_printed_problem(),
			problem_folded: page.homework.is_problem_folded(),
			problem_picked: page.homework.problem_picked.clone(),
			problem_walked: page.homework.problem_walked,
			problem_scroll: page.homework.problem_scroll.clone(),
			end_notes: page.homework.visible_end_notes(&page.waits).cloned(),
			end_notes_arrived: page.homework.notes_arrived,
			in_turn_id: page.in_turn_id().cloned(),
			filed_moments: page.homework.filed_moments.clone(),
			scrolled_up: page.homework.scrolled_up,
			column: page.column.clone(),
			turn_scroll: page.turn_scroll.clone(),
			writing: page.writing.clone(),
			view: page.box_view(&model.teacher, cx),
			models: model.agent_models.models.clone(),
			chat_model: page.chat_model.clone(),
			chat_effort: page.chat_effort.clone(),
		}
	}

	/// A lesson not started yet, waiting on Start, with no turn running.
	pub(crate) fn unstarted(&self) -> bool {
		!self.work.as_ref().is_some_and(|w| w.turn_live) && matches!(self.waits, Waits::Nothing(Some(NextKey::Start)))
	}

	/// The plan as the step line draws it. Before the lesson starts it lies open with nothing to fold,
	/// so the learner sees the steps ahead, while the saved `plan_open` stays as it was.
	pub(crate) fn plan_at(&self) -> PlanAt<'_> {
		let unstarted = self.unstarted();
		PlanAt {
			steps: &self.plan_steps,
			jumps: &self.plan_jumps,
			links: &self.plan_links,
			visited: &self.plan_visited,
			done: self.plan_done,
			current: self.plan_current,
			lit: self.plan_lit,
			open: self.plan_open || unstarted,
			folds: !unstarted,
			problems: self.problem_list.as_deref().map(|list| ProblemsAt { list, open: self.open_problem.as_ref().and_then(|p| p.number.as_deref()), blocked: self.problem_blocked }),
		}
	}

	/// A waiting question that is currently unfolded and active (not folded by the learner and not
	/// collapsed into a disclosure bar while the teacher answers a side question).
	pub(crate) fn asking_unfolded(&self) -> bool {
		matches!(&self.waits, Waits::Asking(asking) if !self.folded && !(self.view.busy && asking.sent.is_none()))
	}

	pub(crate) fn turn<'a>(&'a self, page: &'a Entity<LessonPage>, docked: bool, changed: Option<Moment>, space_color: Option<usize>, width: Pixels) -> TurnParts<'a> {
		TurnParts {
			page,
			scroll: &self.turn_scroll,
			waits: &self.waits,
			failure: self.failure.as_ref(),
			space_color,
			view: self.view.clone(),
			writing: &self.writing,
			docked: docked.then_some(self.folded),
			changed,
			width,
			models: &self.models,
			current_model: self.chat_model.as_deref(),
			current_effort: self.chat_effort.as_deref(),
		}
	}
}
