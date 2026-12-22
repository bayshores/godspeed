//! Live `gs_services` lesson streaming, event subscriptions, reloads, and reading-column block
//! reconciliation for `LessonPage`.

use std::collections::{HashMap, HashSet, VecDeque};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use gpui_kit::{Context, Entity, EntityId, SharedString, Task};
use gs_base::events::EventKind;
use gs_core::session::turn_cause::TurnCause;
use gs_services::turns::learner_sent::SentFrom;
use gs_services::turns::{TurnStreamEvent, is_turn_running};
use gs_services::workspace::{chat_effort_view, chat_model_view};

use super::lesson::{AnsweredBlock, Block, LessonPage, Waits, Work};
use super::lesson_state::Failed;
use super::live_stream::{LiveTurnHooks, LiveTurnStream, PassageStep, finish_passage, push_passage_delta};
use crate::bridge;
use crate::motion::moment::Moment;
use crate::reading::TeacherText;
use crate::records::agent_models::read_chat_picks;
use crate::records::lesson::{LiveWork, idea_picks_of, read_lesson_page, read_work, saved_title};
use crate::records::lesson_items::RecordItem;
use crate::records::lesson_panels::read_stats_from;
use crate::records::lesson_sheets::{LessonExtras, read_lesson_extras_from};

impl LessonPage {
	/// Subscribes to server events for `chat_id` so live work, turn start/settle and record
	/// updates stay synchronized without polling.
	pub(super) fn watch_chat(&mut self, chat_id: SharedString, cx: &mut Context<Self>) {
		let Some(app) = self.app.clone() else { return };
		let kinds: &'static [EventKind] = &[
			EventKind::ChatsChanged,
			EventKind::LearnerSent,
			EventKind::TurnStarted,
			EventKind::TurnSettled,
			EventKind::LessonWork,
			EventKind::RecordChanged,
			EventKind::JobsChanged,
			EventKind::VaultNotesChanged,
			EventKind::AgentHealth,
			EventKind::TestRun,
			EventKind::SpacesChanged,
		];
		self._events = bridge::on_event(&app.events, kinds, cx, move |page, event, cx| {
			if page.chat_id.as_ref() != Some(&chat_id) {
				return;
			}
			let event_chat = event.payload["chatId"].as_str();
			if event_chat.is_some() && event_chat != Some(chat_id.as_ref()) {
				return;
			}
			match event.kind {
				EventKind::ChatsChanged => {
					if !page.sending && page.stream_chat.is_none() {
						page.reload_chat(chat_id.clone(), cx);
					}
				}
				// The record holds what was sent by now, from a terminal too. A question answered on
				// this page keeps its judged card until the reply ends. A line that steers the running
				// reply is saved only as it ends, so a read now would show nothing new.
				EventKind::LearnerSent if event.payload["steer"].as_bool() == Some(true) => {}
				EventKind::LearnerSent => {
					let answered_here = SentFrom::of(&event.payload) == Some(SentFrom::Window) && matches!(&page.waits, Waits::Asking(asking) if asking.sent.is_some());
					if !answered_here {
						page.reload_chat(chat_id.clone(), cx);
					}
				}
				EventKind::TurnStarted => page.turn_started(chat_id.clone(), cx),
				EventKind::LessonWork | EventKind::JobsChanged => {
					page.reload_work(chat_id.clone(), cx);
				}
				EventKind::TurnSettled => {
					page.finish_stream_passage(cx);
					page.stream_chat = None;
					page._stream = Task::ready(());
					page.sending = false;
					page.reload_chat(chat_id.clone(), cx);
				}
				EventKind::RecordChanged => {
					if event_chat == Some(chat_id.as_ref()) {
						page.reload_chat(chat_id.clone(), cx);
					}
				}
				// After a test run in the terminal, the open problem's card shows the run.
				EventKind::VaultNotesChanged | EventKind::TestRun => {
					page.reload_extras(chat_id.clone(), cx);
				}
				EventKind::SpacesChanged => page.space_files_changed(cx),
				EventKind::AgentHealth => {
					page.reload_chat_picks(chat_id.clone(), cx);
				}
				_ => {}
			}
		});
	}

	/// A turn of this chat started, from this page or elsewhere: a job's result woke the teacher,
	/// or the learner typed in the terminal. What failed before is over, with a pick kept for its
	/// Try again.
	pub(crate) fn turn_started(&mut self, chat_id: SharedString, cx: &mut Context<Self>) {
		self.failure = None;
		self.attach_live_stream(chat_id.clone(), cx);
		self.reload_work(chat_id.clone(), cx);
		self.refresh_review(chat_id, cx);
	}

	/// Reads the saved title, resolved model/effort, Ideas picks, stats and documents of a lesson
	/// whose first turn starts before its record is read, from one chat load.
	pub(super) fn read_title(&mut self, chat_id: SharedString, cx: &mut Context<Self>) {
		let Some(app) = self.app.clone() else { return };
		let id = chat_id.to_string();
		self._load = bridge::read(
			cx,
			"lesson-title",
			move || {
				app.stores.chats.get_chat(&id).map(|chat| {
					let raw = Arc::new(chat);
					let title = saved_title(&raw).map(str::to_owned);
					let model = chat_model_view(&app, &raw).map(SharedString::from);
					let effort = chat_effort_view(&app, &raw).map(SharedString::from);
					let ideas = idea_picks_of(&app, &raw, &id);
					let stats = read_stats_from(&app, &id, &raw);
					(title, model, effort, ideas, stats, raw)
				})
			},
			move |page, read, cx| {
				if page.chat_id.as_ref() != Some(&chat_id) {
					return;
				}
				match read {
					Ok(Some((title, model, effort, ideas, stats, raw))) => {
						let mut changed = page.ideas != ideas || page.panels.stats != stats;
						page.ideas = ideas;
						page.apply_stats(stats);
						page.reload_documents_from(chat_id.clone(), raw, cx);
						if let Some(title) = title {
							page.title = SharedString::from(title);
							page.refresh_frame(cx);
							changed = true;
						}
						if page.chat_model != model || page.chat_effort != effort {
							page.chat_model = model;
							page.chat_effort = effort;
							changed = true;
						}
						if changed {
							cx.notify();
						}
					}
					Ok(None) => eprintln!("[lesson] no saved lesson {chat_id} to read its title from"),
					Err(why) => eprintln!("[lesson] could not read the title of {chat_id}: {why}"),
				}
			},
		);
	}

	/// Refreshes end-of-lesson vault notes, open problem extras, stats and documents from one chat
	/// read without reloading the full transcript.
	pub(super) fn reload_extras(&mut self, chat_id: SharedString, cx: &mut Context<Self>) {
		let Some(app) = self.app.clone() else { return };
		self.homework.notes_reload_pending = true;
		let id = chat_id.to_string();
		self._extras = bridge::read(
			cx,
			"lesson-extras",
			move || {
				app.stores.chats.get_chat(&id).map(|chat| {
					let raw = Arc::new(chat);
					let extras = read_lesson_extras_from(&app, &id, &raw);
					let stats = read_stats_from(&app, &id, &raw);
					(extras, stats, raw)
				})
			},
			move |page, read, cx| {
				if page.chat_id.as_ref() != Some(&chat_id) {
					return;
				}
				page.homework.notes_reload_pending = false;
				match read {
					Ok(Some((extras, stats, raw))) => {
						page.apply_stats(stats);
						page.apply_extras(extras, true, cx);
						page.reload_documents_from(chat_id, raw, cx);
						cx.notify();
					}
					Ok(None) => {
						page.apply_extras(LessonExtras::default(), true, cx);
						cx.notify();
					}
					Err(why) => eprintln!("[lesson] could not read extras for {chat_id}: {why}"),
				}
			},
		);
	}

	/// Reloads only the lesson's resolved model and effort, e.g. after switching agents or a failed save.
	pub(super) fn reload_chat_picks(&mut self, chat_id: SharedString, cx: &mut Context<Self>) {
		let Some(app) = self.app.clone() else { return };
		let id = chat_id.to_string();
		bridge::read(cx, "lesson-picks", move || read_chat_picks(&app, &id), move |page, read, cx| {
			if page.chat_id.as_ref() != Some(&chat_id) {
				return;
			}
			match read {
				Ok(Some((model, effort))) if page.chat_model != model || page.chat_effort != effort => {
					page.chat_model = model;
					page.chat_effort = effort;
					cx.notify();
				}
				Ok(_) => {}
				Err(why) => eprintln!("[lesson] could not read picks for {chat_id}: {why}"),
			}
		})
		.detach();
	}

	/// Reloads persisted record, live work and failure for `chat_id` on a background thread.
	pub(super) fn reload_chat(&mut self, chat_id: SharedString, cx: &mut Context<Self>) {
		let Some(app) = self.app.clone() else { return };
		let id = chat_id.to_string();
		self._load = bridge::read(
			cx,
			"lesson-read",
			move || read_lesson_page(&app, &id),
			move |page, read, cx| {
				if page.chat_id.as_ref() != Some(&chat_id) {
					return;
				}
				match read {
					Ok(loaded) => {
						let running = loaded.load.running;
						page.ideas = loaded.ideas;
						if let Some(stats) = loaded.stats {
							page.apply_stats(stats);
						}
						page.apply_load(loaded.load, cx);
						if let Some(raw) = loaded.raw {
							page.reload_documents_from(chat_id.clone(), raw, cx);
						}
						if running {
							page.attach_live_stream(chat_id, cx);
						}
					}
					Err(why) => {
						eprintln!("[lesson] could not read {chat_id}: {why}");
						page.failure = Some(Failed::line("Couldn't load this lesson."));
						cx.notify();
					}
				}
			},
		);
	}

	pub(super) fn reload_work(&mut self, chat_id: SharedString, cx: &mut Context<Self>) {
		let Some(app) = self.app.clone() else { return };
		let id = chat_id.to_string();
		self._work = bridge::read(
			cx,
			"lesson-work",
			move || (read_work(&app, &id), is_turn_running(&app, &id)),
			move |page, read, cx| {
				if page.chat_id.as_ref() != Some(&chat_id) {
					return;
				}
				match read {
					Ok((work, running)) => {
						page.apply_work(work, running, cx);
						cx.notify();
					}
					Err(why) => eprintln!("[lesson] could not read work for {chat_id}: {why}"),
				}
			},
		);
	}

	/// Rebuilds the reading column from `items`, reusing unchanged `TeacherText` entities so
	/// selections, Find highlights, parsed math, and subscriptions survive reloads. Returns the
	/// indices of newly gained blocks (excluding live `ToolGroup`s already shown before settle).
	pub(crate) fn rebuild_blocks(&mut self, mut items: Vec<RecordItem>, sheet_labels: &HashMap<usize, SharedString>, running: bool, cx: &mut Context<Self>) -> Vec<usize> {
		self.keep_shown_files(&mut items);
		let mut old_blocks = std::mem::take(Rc::make_mut(&mut self.blocks));
		let prev_len = old_blocks.len();
		let live_tail = self.live_blocks_start.take().map_or_else(Vec::new, |start| old_blocks.split_off(start.min(old_blocks.len())));
		let known = old_blocks.len();
		let shown_live_groups: HashSet<SharedString> = live_tail
			.iter()
			.filter_map(|b| match b {
				Block::ToolGroup(group) => Some(group.first_call_id.clone()),
				_ => None,
			})
			.collect();
		let mut reusable: HashMap<String, VecDeque<Entity<TeacherText>>> = HashMap::new();
		let pool = if running {
			old_blocks.into_iter().chain(Vec::new())
		} else {
			old_blocks.into_iter().chain(live_tail.clone())
		};
		for block in pool {
			if let Block::Passage { text, .. } = block {
				let written = text.read(cx).written().to_owned();
				reusable.entry(written).or_default().push_back(text);
			}
		}
		let mut next_blocks = Vec::with_capacity(items.len() + live_tail.len() + 1);
		let mut added_passage = false;
		let mut passage_idx: usize = 0;
		for item in items {
			match item {
				RecordItem::Teacher(text) => {
					let passage = self.reuse_or_new_passage(&mut reusable, &text, &mut added_passage, cx);
					let label = sheet_labels.get(&passage_idx).cloned();
					passage_idx += 1;
					next_blocks.push(Block::Passage { label, text: passage });
				}
				// A lead is no step of its own, so it takes no step label.
				RecordItem::Lead(text) => {
					let passage = self.reuse_or_new_passage(&mut reusable, &text, &mut added_passage, cx);
					next_blocks.push(Block::Passage { label: None, text: passage });
				}
				RecordItem::UpNext(title) => next_blocks.push(Block::UpNext { title }),
				RecordItem::Learner(text, files) => next_blocks.push(Block::Plate(text, files)),
				RecordItem::Concluded(concluded) => next_blocks.push(Block::Concluded(concluded)),
				RecordItem::Aside(line) => next_blocks.push(Block::Aside(line)),
				RecordItem::Answered(answered) => next_blocks.push(Block::Answered(AnsweredBlock::from_record(answered))),
				RecordItem::Thinking { id, text } => next_blocks.push(Block::Thinking { id, text }),
				RecordItem::Figure(figure) => next_blocks.push(Block::Figure(figure)),
				RecordItem::Visual(visual) => next_blocks.push(Block::Visual(visual)),
				RecordItem::Demo(demo) => next_blocks.push(Block::Demo(demo)),
				RecordItem::ToolGroup(group) => next_blocks.push(Block::ToolGroup(group)),
				RecordItem::PlanEnded { id, can_resume } => next_blocks.push(Block::PlanEnded { id, can_resume }),
			}
		}
		let persisted_len = next_blocks.len();
		let gained: Vec<usize> = (known..persisted_len)
			.filter(|&ix| !matches!(&next_blocks[ix], Block::ToolGroup(group) if shown_live_groups.contains(&group.first_call_id)))
			.collect();
		if running && !live_tail.is_empty() {
			self.live_blocks_start = Some(persisted_len);
			next_blocks.extend(live_tail);
		}
		// Find's places are counted by block, in every block's words, so a block more or less counts them again.
		self.blocks = Rc::new(next_blocks);
		self.moves.arrivals.trim(self.blocks.len());
		self.sync_played_verdicts(!self.record_loaded, cx);
		let live_passages: HashSet<EntityId> = self
			.blocks
			.iter()
			.filter_map(|b| match b {
				Block::Passage { text, .. } => Some(text.entity_id()),
				_ => None,
			})
			.chain(self.stream_passage.iter().map(|(text, _)| text.entity_id()))
			.collect();
		self._opened.retain(|id, _| live_passages.contains(id));
		let removed_passage = reusable.values().any(|q| !q.is_empty());
		if (added_passage || removed_passage || self.blocks.len() != prev_len) && self.find.is_some() {
			self.refresh_find(cx);
		}
		gained
	}

	fn reuse_or_new_passage(
		&mut self,
		reusable: &mut HashMap<String, VecDeque<Entity<TeacherText>>>,
		text: &str,
		added: &mut bool,
		cx: &mut Context<Self>,
	) -> Entity<TeacherText> {
		if let Some(existing) = reusable.get_mut(text).and_then(VecDeque::pop_front) {
			if existing.read(cx).is_streaming() {
				existing.update(cx, TeacherText::finish);
			}
			return existing;
		}
		*added = true;
		self.new_passage(text, cx)
	}

	/// Attaches to the chat's active `TurnHandle` and pushes streamed assistant text deltas into
	/// `TeacherText::push`.
	pub(super) fn attach_live_stream(&mut self, chat_id: SharedString, cx: &mut Context<Self>) {
		let Some(app) = self.app.clone() else { return };
		if self.stream_chat.as_ref() == Some(&chat_id) {
			return;
		}
		// Clear stale live blocks before replaying the newly attached stream's wire log.
		if let Some(start) = self.live_blocks_start.take() {
			Rc::make_mut(&mut self.blocks).truncate(start);
		}
		self.stream_passage = None;
		self.stream_chat = Some(chat_id.clone());
		self._stream = LiveTurnStream::attach(
			app,
			chat_id,
			"lesson-attach",
			LiveTurnHooks::<Self> {
				is_current: |page, id| page.chat_id.as_ref() == Some(id),
				on_event: LessonPage::handle_stream_event,
				on_missing: |page, id| {
					if page.stream_chat.as_ref() == Some(id) {
						page.stream_chat = None;
					}
				},
				on_done: |page, id, cx| {
					if page.stream_chat.as_ref() == Some(id) {
						page.finish_stream_passage(cx);
						page.stream_chat = None;
					}
				},
			},
			cx,
		);
	}

	fn handle_stream_event(&mut self, event: TurnStreamEvent, cx: &mut Context<Self>) -> bool {
		match event {
			TurnStreamEvent::MessageUpdate(full) => {
				if !full.is_empty() {
					self.push_stream_text(&full, cx);
				}
				true
			}
			TurnStreamEvent::TextEnd => {
				// Flush buffered text first so a late timer never re-arms the caret after finish().
				self.flush_stream_buffer(cx);
				if let Some((passage, _)) = &self.stream_passage {
					passage.update(cx, TeacherText::finish);
				}
				true
			}
			TurnStreamEvent::MessageEnd(full) => {
				if !full.is_empty() {
					self.stream_buffered = None;
					self.stream_flush_pending = false;
					self._stream_flush = Task::ready(());
					self.apply_stream_text(&full, cx);
				}
				self.finish_stream_passage(cx);
				true
			}
			TurnStreamEvent::ToolStart(call) => {
				self.handle_tool_start(call, cx);
				true
			}
			TurnStreamEvent::ToolEnd { call_id, is_error, output_preview, output_trimmed, .. } => {
				self.handle_tool_end(&call_id, is_error, output_preview, output_trimmed, cx);
				true
			}
			TurnStreamEvent::Error(why) => {
				if self.reading_file_id.take().is_some() {
					self.refresh_frame(cx);
				}
				self.failure = Some(Failed::line(why));
				self.finish_stream_passage(cx);
				cx.notify();
				false
			}
			TurnStreamEvent::Done => {
				self.finish_stream_passage(cx);
				false
			}
		}
	}

	/// Coalesces incoming streamed text deltas (~40 ms window) so rapid token bursts do not re-parse
	/// Markdown or notify `Frame` on every token, while keeping the first token immediate.
	pub(super) fn push_stream_text(&mut self, full: &str, cx: &mut Context<Self>) {
		const STREAM_FLUSH: std::time::Duration = std::time::Duration::from_millis(40);
		if self.stream_passage.is_none() {
			self.stream_buffered = None;
			self.stream_flush_pending = false;
			self._stream_flush = Task::ready(());
			self.stream_last_flush = Some(cx.background_executor().now());
			self.apply_stream_text(full, cx);
			return;
		}
		let now = cx.background_executor().now();
		let elapsed = self.stream_last_flush.map(|last| now.saturating_duration_since(last));
		if elapsed.is_none_or(|d| d >= STREAM_FLUSH) {
			self.stream_buffered = None;
			self.stream_flush_pending = false;
			self._stream_flush = Task::ready(());
			self.stream_last_flush = Some(now);
			self.apply_stream_text(full, cx);
			return;
		}
		self.stream_buffered = Some(full.to_owned());
		if !self.stream_flush_pending {
			self.stream_flush_pending = true;
			let wait = STREAM_FLUSH.saturating_sub(elapsed.unwrap_or_default());
			self._stream_flush = cx.spawn(async move |page, cx| {
				cx.background_executor().timer(wait).await;
				let _ = page.update(cx, |page, cx| page.flush_stream_buffer(cx));
			});
		}
	}

	fn flush_stream_buffer(&mut self, cx: &mut Context<Self>) {
		self.stream_flush_pending = false;
		self._stream_flush = Task::ready(());
		if let Some(full) = self.stream_buffered.take() {
			self.stream_last_flush = Some(cx.background_executor().now());
			self.apply_stream_text(&full, cx);
		}
	}

	/// Appends the newly arrived suffix of `full` to the active streaming `TeacherText`.
	fn apply_stream_text(&mut self, full: &str, cx: &mut Context<Self>) {
		let mut layout_changed = false;
		if !full.trim().is_empty() && self.reading_file_id.take().is_some() {
			layout_changed = true;
			self.refresh_frame(cx);
		}
		if let Some(work) = &mut self.work
			&& work.writing.is_none()
		{
			work.writing = Some(Moment::now(cx));
			layout_changed = true;
		}
		let mut stream_passage = self.stream_passage.take();
		let step = push_passage_delta(&mut stream_passage, full, |text, cx| self.new_streaming_passage(text, cx), cx);
		self.stream_passage = stream_passage;
		match step {
			PassageStep::Unchanged | PassageStep::Appended => {
				if layout_changed {
					cx.notify();
				}
			}
			PassageStep::Replaced(fresh) => {
				let blocks = Rc::make_mut(&mut self.blocks);
				if self.live_blocks_start.is_some_and(|start| start < blocks.len())
					&& let Some(Block::Passage { text, .. }) = blocks.last_mut()
				{
					*text = fresh;
				} else {
					if self.live_blocks_start.is_none() {
						self.live_blocks_start = Some(blocks.len());
					}
					blocks.push(Block::Passage { label: None, text: fresh });
				}
				self.refresh_find(cx);
				cx.notify();
			}
			PassageStep::Created(passage) => {
				if self.live_blocks_start.is_none() {
					self.live_blocks_start = Some(self.blocks.len());
				}
				self.push_block(Block::Passage { label: None, text: passage }, cx);
				cx.notify();
			}
		}
	}

	/// A passage whose letters are still showing hurries them once something is drawn below it: a
	/// block after it, or with `below_last` something under the column (a check, the lesson's end
	/// line, what the learner sent). Gives how long until every hurried letter has begun to show.
	pub(super) fn hurry_covered_passages(&self, below_last: bool, cx: &mut Context<Self>) -> Option<Duration> {
		let last = self.blocks.len().saturating_sub(1);
		let mut longest = None;
		for (ix, block) in self.blocks.iter().enumerate() {
			if let Block::Passage { text, .. } = block
				&& (ix < last || below_last)
			{
				longest = longest.max(text.update(cx, TeacherText::hurry));
			}
		}
		longest
	}

	pub(super) fn finish_stream_passage(&mut self, cx: &mut Context<Self>) {
		self.flush_stream_buffer(cx);
		self.stream_last_flush = None;
		finish_passage(&mut self.stream_passage, cx);
	}

	pub(crate) fn apply_work(&mut self, work: LiveWork, running: bool, cx: &mut Context<Self>) {
		let turn_live = running || work.live;
		let prev_reading = self.reading_file_id.clone();
		self.reading_file_id = if turn_live { work.reading_file_id.clone() } else { None };
		let live_job_ids: HashSet<&SharedString> = work.jobs.iter().map(|job| &job.id).collect();
		self.stopping_jobs.retain(|id| live_job_ids.contains(id));
		if !turn_live && work.approvals.is_empty() && work.jobs.is_empty() {
			self.work = None;
			self.approvals.reset();
			if !work.steps.is_empty() {
				self.steps = work.steps.into_iter().map(|s| s.text).collect();
			}
			self.tell_frame_work(cx);
			if self.reading_file_id != prev_reading {
				self.refresh_frame(cx);
			}
			return;
		}
		let live_ids: Vec<SharedString> = work.approvals.iter().map(|a| a.id.clone()).collect();
		self.approvals.prune(&live_ids);
		let cause = work.cause.unwrap_or_else(|| self.work.as_ref().map_or(TurnCause::Message, |w| w.cause));
		let number = if turn_live { self.work.as_ref().and_then(|w| w.number) } else { None };
		let opened = self.work.as_ref().map_or_else(|| Moment::now(cx), |w| w.opened);
		let writing = if turn_live { self.work.as_ref().and_then(|w| w.writing) } else { None };
		let reading = if turn_live { self.work.as_ref().and_then(|w| w.reading.clone()) } else { None };
		self.steps = if turn_live { work.steps.into_iter().map(|s| s.text).collect() } else { Vec::new() };
		self.work = Some(Work { turn_live, cause, number, opened, writing, approvals: work.approvals, reading, jobs: work.jobs });
		self.sync_writing_box(cx);
		self.tell_frame_work(cx);
		if self.reading_file_id != prev_reading {
			self.refresh_frame(cx);
		}
	}

	/// Clears the main turn's live state while keeping any running background helpers or idle
	/// background approvals intact.
	pub(super) fn clear_turn_work(&mut self) {
		self.reading_file_id = None;
		let keep = self.work.as_mut().is_some_and(|work| {
			work.turn_live = false;
			work.number = None;
			work.writing = None;
			work.reading = None;
			!work.approvals.is_empty() || !work.jobs.is_empty()
		});
		if !keep {
			self.work = None;
		}
	}

	pub(super) fn begin_local_work(&mut self, cause: TurnCause, cx: &mut Context<Self>) {
		self.following = true;
		self.steps.clear();
		let number = (cause == TurnCause::First).then_some(1);
		let (approvals, jobs) = self.work.as_ref().map_or_else(|| (Vec::new(), Vec::new()), |w| (w.approvals.clone(), w.jobs.clone()));
		self.work = Some(Work { turn_live: true, cause, number, opened: Moment::now(cx), writing: None, approvals, reading: None, jobs });
		self.sync_writing_box(cx);
		self.tell_frame_work(cx);
		cx.notify();
	}
}
