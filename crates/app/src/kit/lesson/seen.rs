//! What the lesson page shows this frame, read from `LessonPage` once, and the plan and turn
//! drawn from it.

use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use gpui_kit::component::input::{InputState, TextareaState};
use gpui_kit::{App, Entity, Pixels, ScrollHandle, SharedString, WeakEntity};

use super::plan::PlanAt;
use super::turn::TurnParts;
use crate::derive::ideas::{ChatFact, IdeaFacts};
use crate::frame::Frame;
use crate::motion::moment::Moment;
use crate::pages::lesson::{Arrivals, Block, Failed, LessonModel, LessonPage, Waits, Work};
use crate::derive::lesson_box::BoxView;
use crate::records::agent_models::AgentModels;
use crate::records::lesson_sheets::{EndNotesData, OpenProblem, ProblemListItem};
use crate::writing::WritingBox;

/// What the lesson page shows this frame, taken from `LessonPage` in one read.
pub(crate) struct LessonSeen {
	pub(crate) blocks: Rc<Vec<Block>>,
	pub(crate) waits: Waits,
	pub(crate) waits_changed: Option<Moment>,
	pub(crate) work: Option<Work>,
	pub(crate) has_steps: bool,
	pub(crate) plan_running: bool,
	pub(crate) plan_steps: Vec<SharedString>,
	pub(crate) plan_links: Vec<(usize, usize)>,
	pub(crate) plan_visited: Vec<bool>,
	pub(crate) plan_current: Option<usize>,
	pub(crate) plan_lit: Option<(usize, Moment)>,
	/// The lesson rests at its last topic's stop.
	pub(crate) at_end: bool,
	/// The problem list, when the lesson works through one.
	pub(crate) problem_list: Option<Vec<ProblemListItem>>,
	pub(crate) failure: Option<Failed>,
	pub(crate) printed: bool,
	pub(crate) open_problem: Option<OpenProblem>,
	pub(crate) end_notes: Option<EndNotesData>,
	pub(crate) end_notes_arrived: Option<Moment>,
	pub(crate) in_turn_id: Option<SharedString>,
	pub(crate) live_blocks_start: Option<usize>,
	pub(crate) filed_moments: HashMap<SharedString, Moment>,
	pub(crate) tool_toggle_moments: HashMap<SharedString, Moment>,
	pub(crate) has_running_tool_group: bool,
	pub(crate) turn_asks: bool,
	pub(crate) running_inline_tools: HashSet<SharedString>,
	/// When the blocks that came during this visit arrived, so each rises in.
	pub(crate) arrivals: Arrivals,
	pub(crate) scrolled_up: bool,
	pub(crate) column: ScrollHandle,
	pub(crate) writing: Entity<WritingBox>,
	pub(crate) written_input: Entity<TextareaState>,
	pub(crate) view: BoxView,
	pub(crate) agent_models: AgentModels,
	pub(crate) chat_model: Option<SharedString>,
	pub(crate) chat_effort: Option<SharedString>,
	pub(crate) title: SharedString,
	/// The folder of a chat begun in a terminal.
	pub(crate) folder: Option<SharedString>,
	pub(crate) renaming: Option<(Entity<InputState>, Option<SharedString>)>,
	/// What Ideas aims at beside the chat, and the chat itself.
	pub(crate) ideas: Rc<IdeaFacts>,
	pub(crate) chat: ChatFact,
	pub(crate) frame: WeakEntity<Frame>,
	/// A chat in no space, from before every chat had one: read only until it is moved into one.
	pub(crate) unsorted: bool,
	pub(crate) resuming_plan: bool,
}

impl LessonSeen {
	pub(crate) fn of(model: &LessonModel, cx: &App) -> Self {
		let page = model.page.read(cx);
		let chat = page.chat_fact();
		let (has_running_tool_group, running_inline_tools) = if page.work.as_ref().is_some_and(|w| w.turn_live) {
			page.running_inline_tools()
		} else {
			(false, HashSet::new())
		};
		Self {
			blocks: Rc::clone(&page.blocks),
			waits: page.waits.clone(),
			waits_changed: page.waits_changed,
			work: page.work.clone(),
			has_steps: !page.steps.is_empty(),
			plan_running: page.plan_running,
			plan_steps: page.plan_steps.clone(),
			plan_links: page.plan_links.clone(),
			plan_visited: page.plan_visited.clone(),
			plan_current: page.current,
			plan_lit: page.lit,
			at_end: page.at_end,
			problem_list: page.has_problem_list().then(|| page.homework.problem_list.clone()),
			failure: page.failure.clone(),
			printed: page.printed,
			open_problem: page.homework.open_problem.clone(),
			end_notes: page.homework.visible_end_notes(page.at_end).cloned(),
			end_notes_arrived: page.homework.notes_arrived,
			in_turn_id: page.in_turn_id().cloned(),
			live_blocks_start: page.live_blocks_start,
			filed_moments: page.homework.filed_moments.clone(),
			tool_toggle_moments: page.tool_toggle_moments.clone(),
			has_running_tool_group,
			turn_asks: page.work.as_ref().is_some_and(Work::turn_asks),
			running_inline_tools,
			arrivals: page.moves.arrivals.clone(),
			scrolled_up: page.homework.scrolled_up,
			column: page.column.clone(),
			writing: page.writing.clone(),
			written_input: page.written_input.clone(),
			view: page.box_view(cx),
			agent_models: model.agent_models.clone(),
			chat_model: page.chat_model.clone(),
			chat_effort: page.chat_effort.clone(),
			title: page.title().clone(),
			folder: page.folder(cx),
			renaming: page.panels.rename.as_ref().map(|r| (r.field.clone(), r.error.clone())),
			ideas: model.ideas.clone(),
			chat,
			frame: model.frame.downgrade(),
			unsorted: page.unsorted(),
			resuming_plan: page.resuming_plan,
		}
	}

	/// The keys that write into the chat rest, as while the teacher works: it works, or the chat is
	/// read-only.
	pub(crate) fn keys_rest(&self) -> bool {
		self.view.busy || self.unsorted
	}

	/// The plan as the narrow bar and map button read it.
	pub(crate) fn plan_at(&self) -> PlanAt<'_> {
		PlanAt {
			steps: &self.plan_steps,
			links: &self.plan_links,
			visited: &self.plan_visited,
			current: self.plan_current,
			lit: self.plan_lit,
			problems: self.problem_list.as_deref(),
			open_problem: self.open_problem.as_ref(),
		}
	}

	pub(crate) fn turn<'a>(&'a self, page: &'a Entity<LessonPage>, changed: Option<Moment>, space_color: Option<usize>, width: Pixels) -> TurnParts<'a> {
		TurnParts {
			page,
			waits: &self.waits,
			failure: self.failure.as_ref(),
			space_color,
			view: self.view.clone(),
			writing: &self.writing,
			at_end: self.at_end,
			changed,
			width,
			agent_models: &self.agent_models,
			current_model: self.chat_model.as_deref(),
			current_effort: self.chat_effort.as_deref(),
			ideas: (&self.ideas, &self.chat),
			frame: &self.frame,
			unsorted: self.unsorted,
		}
	}
}
