//! What a terminal does with the app's events about its chat: a turn's start and settle, what
//! the learner sent elsewhere, the open problem's test runs and record changes made with no turn.

use gs_base::events::{Event, EventKind};
use gs_core::messages::role::Role;
use gs_core::session::problem_testing::{TestRun, TestRunEvent};
use gs_json::Json;
use gs_services::turns::active_turns::{SettledTurn, started_turn};
use gs_services::turns::learner_sent::SentFrom;
use gs_services::turns::{TurnStreamEvent, is_turn_running};
use tokio::sync::mpsc::UnboundedReceiver;

use super::typed::HeldLine;
use super::{PROMPT, Terminal, blocking, next_stream_event, question_key};
use crate::derive::learner_files::learner_said;
use crate::derive::lesson::Verdict;
use crate::records::lesson::{LessonLoad, read_settled_lesson};
use crate::records::lesson_items::{PLAN_RESUMED_LINE, RecordItem};
use crate::terminal::text::{answered_text, sent_text, test_run_text};

impl Terminal {
	/// One of the app's events. `turn`: the stream of the turn this terminal follows.
	pub(super) async fn heard(&mut self, event: Event, turn: &mut Option<UnboundedReceiver<TurnStreamEvent>>) -> Result<(), String> {
		if !self.is_about(&event) {
			return Ok(());
		}
		match event.kind {
			EventKind::TurnStarted => match started_turn(&event.payload) {
				Some(number) => self.turn_began(turn, number).await,
				None => eprintln!("[terminal command] a turn start whose turn cannot be read: {:?}", event.payload),
			},
			EventKind::TurnSettled => {
				let Some(settled) = SettledTurn::of(&event.payload) else {
					eprintln!("[terminal command] a turn's settle whose turn cannot be read: {:?}", event.payload);
					return Ok(());
				};
				self.awaiting_settle = false;
				// The turn's last words first: its stream ends with it. A later turn, joined as the
				// terminal opened, goes on.
				while turn.is_some() && self.following.is_some_and(|following| following <= settled.turn) {
					let event = next_stream_event(turn).await;
					if self.on_stream_event(event).await? {
						*turn = None;
					}
				}
				self.settled(&settled).await?;
			}
			EventKind::LearnerSent => self.heard_sent(&event.payload).await?,
			EventKind::LessonWork => self.show_work().await?,
			EventKind::TestRun => self.test_told(&event.payload, turn.is_some() || self.awaiting_settle).await?,
			// An answer that left a second question waiting, or a change made in the window.
			EventKind::RecordChanged if turn.is_none() => self.changed().await?,
			_ => {}
		}
		Ok(())
	}

	/// The prompt a turned-away line waited for, unless what printed since ended with one.
	pub(super) async fn give_owed_prompt(&mut self) -> Result<(), String> {
		self.owes_prompt = false;
		if self.prompted { Ok(()) } else { self.say_apart(PROMPT).await }
	}

	/// A turn ended: prints what it added to the record, leaving out the words its stream already
	/// printed, then what waits for the learner. The chat is read as that turn left it, so a turn
	/// begun since prints at its own settle.
	pub(super) async fn settled(&mut self, settled: &SettledTurn) -> Result<(), String> {
		let streamed = self.streamed.take_if(|streamed| *streamed == settled.turn).is_some();
		for sent in std::mem::take(&mut self.sent_meanwhile) {
			self.say_apart(&format!("{sent}\n\n")).await?;
		}
		let Some(chat_id) = self.chat_id().map(str::to_owned) else { return Ok(()) };
		// A reply this terminal asked for that did not start was told as its line was turned away.
		let told = matches!(self.held, Some(HeldLine::TryAgain { begun, .. }) if begun == settled.turn);
		let (app, settled) = (self.app.clone(), settled.clone());
		let load = blocking("terminal command read", move || read_settled_lesson(&app, &chat_id, &settled)).await?;
		self.show(&load, streamed, load.failure.as_deref().filter(|_| !told)).await
	}

	/// The record changed with no turn of its own: prints what is new and what waits now. A running
	/// turn shows the change when it ends.
	pub(super) async fn changed(&mut self) -> Result<(), String> {
		let Some(chat_id) = self.chat_id().map(str::to_owned) else { return Ok(()) };
		if is_turn_running(&self.app, &chat_id) {
			return Ok(());
		}
		let load = self.load(&chat_id).await?;
		self.say_plan_is_back(&load).await?;
		// A turn whose stream just ended, and which has yet to settle, already printed its words.
		self.show(&load, self.streamed.is_some(), None).await
	}

	/// Undo and Resume plan take the plan's end out of the record while nothing was sent since. The
	/// line printed for it still stands, so another says the plan goes on, and a question the end
	/// had closed prints again.
	async fn say_plan_is_back(&mut self, load: &LessonLoad) -> Result<(), String> {
		let (Some(record), Some(ended)) = (&load.record, &self.plan_ended) else { return Ok(()) };
		if record.items.iter().any(|item| matches!(item, RecordItem::PlanEnded { id, .. } if id == ended)) {
			return Ok(());
		}
		self.plan_ended = None;
		if let Some(question) = &record.pending {
			self.seen.remove(&question_key(question));
		}
		self.say_apart(&format!("{PLAN_RESUMED_LINE}\n\n")).await
	}

	/// Turn `number` began: follows its stream from the turn's first word, unless one is followed
	/// already. A turn heard of once it ended has none to follow. The record's items print when it
	/// settles, without the words the stream printed, so a reply saved before this terminal heard of
	/// the turn prints once.
	pub(super) async fn turn_began(&mut self, turn: &mut Option<UnboundedReceiver<TurnStreamEvent>>, number: u64) {
		self.awaiting_settle = true;
		if turn.is_none() {
			*turn = self.attach(Some(number)).await;
		}
	}

	/// An input of the learner's to this chat, told as the services took it: one sent in the window
	/// or in another terminal prints, as the window shows it, and this terminal's own never does.
	/// A note sent while the teacher works prints as the turn ends.
	pub(super) async fn heard_sent(&mut self, payload: &Json) -> Result<(), String> {
		let Some(from) = SentFrom::of(payload) else {
			eprintln!("[terminal command] an input whose sender cannot be read: {payload:?}");
			return Ok(());
		};
		let Some(chat_id) = self.chat_id().map(str::to_owned) else { return Ok(()) };
		if self.view.as_ref().is_some_and(|view| view.sent_from() == from) {
			return Ok(());
		}
		let messages = payload["messages"].items();
		let mut lines: Vec<String> = messages
			.iter()
			.filter(|message| Role::User.is(message))
			.map(|message| {
				let (words, files) = learner_said(&message["content"]);
				sent_text(from, &words.join("\n"), &files)
			})
			.collect();
		let answers: Vec<(&str, &Json)> = messages.iter().filter_map(sent_answer).collect();
		if !answers.is_empty() {
			let load = self.load(&chat_id).await?;
			let items = load.record.as_ref().map_or(&[][..], |record| &record.items[..]);
			lines.extend(answers.iter().filter_map(|(call_id, answer)| {
				items.iter().find_map(|item| match item {
					RecordItem::Answered(answered) if answered.tool_call_id.as_ref() == *call_id && answered.verdict != Some(Verdict::Skipped) => Some(answered_text(from, answer, answered)),
					_ => None,
				})
			}));
		}
		if self.awaiting_settle {
			self.sent_meanwhile.extend(lines);
			return Ok(());
		}
		for line in lines {
			self.say_apart(&format!("{line}\n\n")).await?;
		}
		Ok(())
	}

	/// News of the open problem's test: a run began or ended, saves stopped running it, or the run
	/// in flight stopped. `in_turn`: the teacher is working.
	pub(super) async fn test_told(&mut self, payload: &Json, in_turn: bool) -> Result<(), String> {
		let Some(event) = TestRunEvent::from_payload(payload) else {
			eprintln!("[terminal command] a test event that cannot be read: {payload:?}");
			return Ok(());
		};
		match event {
			TestRunEvent::Unwatched { problem_call_id } => {
				self.unwatched = Some(problem_call_id);
				// The chat's own turn says it as it settles, also once its stream has ended. The
				// teacher of another chat ended the watch: no turn of this chat settles, so it is
				// said now.
				if in_turn || self.streamed.is_some() || self.chat_id().is_some_and(|chat_id| is_turn_running(&self.app, chat_id)) {
					return Ok(());
				}
				if self.maybe_say_unwatched().await? && !self.prompted {
					self.say_apart(PROMPT).await?;
				}
				Ok(())
			}
			TestRunEvent::Started => {
				// A message the teacher is in the middle of is not cut in two.
				if !self.streaming.is_empty() {
					return Ok(());
				}
				self.show_test(None, in_turn).await
			}
			// The window stops showing it running; a terminal says nothing.
			TestRunEvent::Stopped => Ok(()),
			TestRunEvent::Finished { run, teacher_next } => {
				// A message the teacher is in the middle of is not cut in two: the latest run that
				// ended is kept for after it.
				if !self.streaming.is_empty() {
					self.held_run = Some(run);
					return Ok(());
				}
				// A pass that wakes the teacher now is followed by its words, not by the learner's line.
				self.show_test(Some(&run), in_turn || teacher_next).await
			}
		}
	}

	/// A run of the test as it begins (None) or as it ended. One that ended gives the line back to
	/// the learner, unless the teacher's words come next (`teacher_next`).
	pub(super) async fn show_test(&mut self, run: Option<&TestRun>, teacher_next: bool) -> Result<(), String> {
		self.say_apart(&format!("{}\n", test_run_text(run))).await?;
		if run.is_some() && !teacher_next { self.say(PROMPT).await } else { Ok(()) }
	}
}

/// The call an input's `message` may answer, and what it sent: a tool's result, or a new topic's
/// first answer. The record's items say which of them answered a question.
fn sent_answer(message: &Json) -> Option<(&str, &Json)> {
	let details = &message["details"];
	match message["toolCallId"].as_str() {
		Some(call_id) => Some((call_id, details)),
		None => Some((details["topicDoneCallId"].as_str()?, &details["answer"])),
	}
}
