//! The scripted teacher's turn on the lesson page: its events, each at its time, change the
//! page's state. An Allow card stops the timeline until the learner answers it, and Stop drops it.

use gpui_kit::{Context, SharedString};
use gs_core::session::turn_cause::TurnCause;

use super::activity::Doing;
use super::lesson::{Asking, Block, LessonPage, NextKey, Question, Waits, Work};
use crate::motion::moment::Moment;
use crate::reading::TeacherText;
use crate::trial::recorded::{PLAN, STEP_TWO};
use crate::trial::teacher::{self, DENIED, Event, Timeline, Turn, play_timeline, search_step};

/// The number of the step a turn's words begin: the first step, the third with the first answer's
/// reply and the fourth with Continue. Other replies go on with the step they are in.
fn number_of(turn: Turn) -> Option<usize> {
	match turn {
		Turn::First => Some(1),
		Turn::Answer { second: false, .. } => Some(3),
		Turn::Next => Some(4),
		Turn::Answer { second: true, .. } | Turn::Ask => None,
	}
}

impl LessonPage {
	pub(super) fn play(&mut self, turn: Turn, cx: &mut Context<Self>) {
		self.run(turn, teacher::turn(turn), cx);
	}

	/// Plays `events` from now, each at its time. The events after an Allow card wait for the
	/// learner, timed from the card.
	fn run(&mut self, turn: Turn, mut events: Timeline, cx: &mut Context<Self>) {
		self.playing = Some(turn);
		self.rest = match events.iter().position(|(_, event)| *event == Event::Allow) {
			Some(card) => {
				let at = events[card].0;
				events.split_off(card + 1).into_iter().map(|(when, event)| (when.saturating_sub(at), event)).collect()
			}
			None => Vec::new(),
		};
		self.task = play_timeline(events, cx, Self::apply);
	}

	fn apply(&mut self, event: Event, cx: &mut Context<Self>) {
		let Some(turn) = self.playing else { return };
		match event {
			Event::Live(cause) => {
				self.steps.clear();
				self.work = Some(Work { cause, reads: false, writing: None, allow: false, since: Moment::now(cx), number: number_of(turn) });
				self.follow_newest();
			}
			Event::Step { words, reads } => {
				self.steps.push(words);
				if let Some(work) = &mut self.work {
					work.reads |= reads;
				}
			}
			Event::Allow => {
				if let Some(work) = &mut self.work {
					work.allow = true;
				}
			}
			Event::Begin => {
				if let Some(work) = &mut self.work {
					work.writing = Some(Moment::now(cx));
				}
				if let Some(number) = number_of(turn) {
					self.current = Some(number - 1);
				}
				let passage = self.passage(number_of(turn), "", cx);
				self.writing_to = Some(self.blocks.len());
				self.blocks.push(passage);
			}
			Event::Write(piece) => {
				if let Some(Block::Passage { text, .. }) = self.writing_to.and_then(|at| self.blocks.get(at)) {
					text.update(cx, |text, cx| text.push(piece, cx));
				}
				self.follow_newest();
			}
			Event::End => self.end(turn, cx),
			Event::Next => self.next(turn, cx),
		}
		// The wait and the words grow with each event, and a column that follows keeps its end in sight.
		if self.following {
			self.column.scroll_to_bottom();
		}
		self.settle_box(cx);
		self.show_work(cx);
		cx.notify();
	}

	/// The reply is finished: the wait goes with its steps, and an answer's verdict shows in Your
	/// turn and in the record, with its step marked done and lit.
	fn end(&mut self, turn: Turn, cx: &mut Context<Self>) {
		self.work = None;
		self.stop_writing(cx);
		match turn {
			Turn::Answer { second, .. } => {
				let sent = match &mut self.waits {
					Waits::Asking(asking) => {
						asking.judged = Some(Moment::now(cx));
						asking.sent.as_ref().map(|(_, verdict)| *verdict)
					}
					Waits::Nothing(_) => None,
				};
				for block in &mut self.blocks {
					if let Block::Answered { verdict: verdict @ None, .. } = block {
						*verdict = sent;
					}
				}
				self.mark_done(if second { 3 } else { 2 }, cx);
			}
			Turn::Next => {
				(self.done, self.current) = (PLAN.len(), None);
			}
			Turn::First => {}
			Turn::Ask => self.playing = None,
		}
	}

	/// The passage being written is done: a source mark it left open shows as written.
	fn stop_writing(&mut self, cx: &mut Context<Self>) {
		if let Some(Block::Passage { text, .. }) = self.writing_to.take().and_then(|at| self.blocks.get(at)) {
			text.update(cx, TeacherText::finish);
		}
	}

	/// `count` steps are done, the last of them lit, and the next one is current.
	fn mark_done(&mut self, count: usize, cx: &mut Context<Self>) {
		self.done = count;
		self.lit = Some((count - 1, Moment::now(cx)));
		self.current = (count < PLAN.len()).then_some(count);
	}

	/// Your turn moves on to what comes after the turn.
	fn next(&mut self, turn: Turn, cx: &mut Context<Self>) {
		self.playing = None;
		let waits = match turn {
			Turn::First => {
				let two = self.passage(Some(2), STEP_TWO, cx);
				self.blocks.extend([two, Block::Figure]);
				(self.done, self.current) = (1, Some(1));
				Waits::Asking(Asking::new(Question::Choice))
			}
			Turn::Answer { second: false, .. } => Waits::Asking(Asking::new(Question::Typed)),
			Turn::Answer { second: true, .. } => Waits::Nothing(Some(NextKey::Continue)),
			Turn::Next => Waits::Nothing(Some(NextKey::DoneForToday)),
			Turn::Ask => return,
		};
		self.waits_now(waits, cx);
	}

	/// "Stop": the turn ends where it is. What was written stays, an answer sent is taken back so
	/// the question waits again, and a first step or Continue can be pressed again.
	pub(crate) fn stop(&mut self, cx: &mut Context<Self>) {
		if self.work.take().is_none() {
			return;
		}
		let turn = self.playing.take();
		(self.task, self.rest) = (gpui_kit::Task::ready(()), Vec::new());
		self.stop_writing(cx);
		match turn {
			Some(Turn::Answer { .. }) => {
				if let Waits::Asking(asking) = &mut self.waits {
					asking.sent = None;
				}
				self.blocks.retain(|block| !matches!(block, Block::Answered { verdict: None, .. }));
			}
			Some(Turn::First) => self.waits_now(Waits::Nothing(Some(NextKey::StartAgain)), cx),
			Some(Turn::Next) => self.waits_now(Waits::Nothing(Some(NextKey::Continue)), cx),
			Some(Turn::Ask) | None => {}
		}
		self.settle_box(cx);
		self.show_work(cx);
		cx.notify();
	}

	/// The Allow card's keys: the teacher goes on, with the search or without it.
	pub(crate) fn answer_allow(&mut self, allowed: bool, cx: &mut Context<Self>) {
		let (Some(turn), Some(work)) = (self.playing, &mut self.work) else { return };
		if !std::mem::take(&mut work.allow) {
			return;
		}
		self.steps.push(if allowed { search_step() } else { DENIED.into() });
		let rest = std::mem::take(&mut self.rest);
		self.run(turn, rest, cx);
		self.show_work(cx);
		cx.notify();
	}

	/// What the teacher is doing, for its row in the sidebar: the newest step while it works.
	pub(crate) fn doing(&self) -> Doing {
		match &self.work {
			None => Doing::Idle,
			Some(work) if work.allow => Doing::NeedsYou,
			Some(_) => Doing::Working(self.steps.last().cloned()),
		}
	}

	/// Activity lists the turn: while the teacher works, why, then its steps.
	pub(super) fn show_work(&self, cx: &mut Context<Self>) {
		let (cause, steps): (Option<TurnCause>, Vec<SharedString>) = (self.work.as_ref().map(|work| work.cause), self.steps.clone());
		if let Some(frame) = self.frame.upgrade() {
			frame.update(cx, |frame, cx| frame.lesson_work(cause, steps, cx));
		}
	}
}
