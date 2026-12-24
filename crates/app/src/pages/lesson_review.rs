//! "From earlier" review question lifecycle (loading, answering, staying until its answer is in the
//! record, skipping, and explanation toggle) for `LessonPage`.

use gpui_kit::{Context, SharedString};
use gs_json::Json;
use gs_services::turns::review::{ReviewReply, answer_review, next_review, skip_review};

use super::lesson::{Asking, Block, LessonPage, Waits};
use super::lesson_state::{Failed, TryAgain};
use crate::bridge;
use crate::derive::lesson::Verdict;
use crate::kit::lesson::review::from_earlier_row;
use crate::motion::moment::Moment;
use crate::pages::Place;
use crate::records::lesson_items::RecordItem;
use crate::records::lesson_questions::{review_key, review_pending_question};

pub(super) const NO_LONGER_OPEN: &str = "That question from earlier is no longer open.";

impl LessonPage {
	/// Checks `gs_services::turns::review::next_review` for an open From earlier question when no
	/// question is on screen. Never opens the wide book by itself.
	pub(super) fn refresh_review(&mut self, chat_id: SharedString, cx: &mut Context<Self>) {
		let Some(app) = self.app.clone() else { return };
		if matches!(self.waits, Waits::Asking(_)) {
			return;
		}
		let id = chat_id.to_string();
		let task = bridge::read(
			cx,
			"lesson-review-next",
			move || next_review(&app, &id),
			move |page, result, cx| {
				if page.chat_id.as_ref() != Some(&chat_id) || matches!(page.waits, Waits::Asking(_)) {
					return;
				}
				match result {
					Ok(Ok(ReviewReply::Next(Some(raw)))) => {
						if let Some(question) = review_pending_question(&raw) {
							let mut asking = Asking::new(question);
							asking.opened = Some(Moment::now(cx));
							page.waits = Waits::Asking(Box::new(asking));
							page.waits_changed = Some(Moment::now(cx));
							page.sync_writing_box(cx);
							cx.notify();
						}
					}
					Ok(Ok(_)) => {}
					Ok(Err(why)) | Err(why) => eprintln!("[lesson] could not load review question for {chat_id}: {why}"),
				}
			},
		);
		task.detach();
	}

	/// Whether the question from earlier on screen stays there over what the record waits for. It does
	/// until `items` hold its answer, so what the learner picked is kept when the teacher asks
	/// something, and the card is drawn once. While a `reply` with no question yet is written, an
	/// answer given under its words stays under them, so its card does not move as the learner reads it.
	pub(super) fn review_stays(&mut self, items: &mut Vec<RecordItem>, reply: bool) -> bool {
		let Waits::Asking(asking) = &mut self.waits else { return false };
		if !asking.question.is_review() {
			return false;
		}
		let key = &asking.question.tool_call_id;
		// The same question may have been answered in this chat before, so only one more is its answer.
		let filed = self.blocks.iter().filter(|block| matches!(block, Block::FromEarlier { asked, .. } if asked == key)).count();
		let mut answers = items.iter().enumerate().filter_map(|(at, item)| match item {
			RecordItem::FromEarlier { id, details } if review_key(&details["of"]) == *key => Some((at, id, details)),
			_ => None,
		});
		let Some((at, id, details)) = answers.nth(filed) else { return true };
		if reply && self.live_blocks_start.is_some() {
			asking.review_row = Some(Box::new(from_earlier_row(details)));
			items.remove(at);
			return true;
		}
		if self.homework.open_whys.remove(key) {
			self.homework.open_whys.insert(id.clone());
		}
		false
	}

	/// A From earlier answer was not saved. Its card opens again, or goes with a question that is
	/// `closed`, and the line says why. The line has no key, since the card sends the answer.
	fn give_back_review(&mut self, of: &Json, closed: bool, line: &'static str, cx: &mut Context<Self>) {
		if closed {
			self.close_review(of, cx);
		} else if let Waits::Asking(asking) = &mut self.waits
			&& asking.question.review_of() == Some(of)
		{
			asking.sent = None;
			asking.review_row = None;
			asking.judged = None;
		}
		self.failure = Some(Failed { line: line.into(), again: TryAgain::Nothing });
		self.sync_writing_box(cx);
		cx.notify();
	}

	/// Takes the card of the question from earlier `of`, which is open no longer, off the page.
	pub(super) fn close_review(&mut self, of: &Json, cx: &mut Context<Self>) {
		if matches!(&self.waits, Waits::Asking(asking) if asking.question.review_of() == Some(of)) {
			self.waits = Waits::Nothing(None);
			self.waits_changed = Some(Moment::now(cx));
			self.read_what_waits(cx);
		}
	}

	/// Saves a From earlier review answer via `gs_services::turns::review::answer_review` without
	/// waking the teacher agent, and displays its `FromEarlierRow` card.
	pub(super) fn send_review_answer(&mut self, of: Json, payload: Json, _verdict: Verdict, review_raw: Option<Json>, cx: &mut Context<Self>) {
		let mut details = review_raw.unwrap_or_else(|| Json::Obj(Default::default()));
		if let Some(obj) = details.as_obj_mut() {
			obj.insert("answer", payload.clone());
		}
		let row = from_earlier_row(&details);
		let review_verdict = row.verdict;
		if let Waits::Asking(asking) = &mut self.waits {
			asking.review_row = Some(Box::new(row));
			asking.judged = Some(Moment::now(cx));
		}
		// The line about an answer that was not saved goes as the learner answers again.
		if self.failure.as_ref().is_some_and(|failed| !failed.has_key()) {
			self.failure = None;
		}
		self.play_verdict_sound(review_key(&of), review_verdict, cx);
		self.sync_writing_box(cx);
		cx.notify();

		let Some(app) = self.app.clone() else { return };
		let Some(chat_id) = self.chat_id.clone() else { return };
		let id = chat_id.to_string();
		let asked = of.clone();
		let task = bridge::read(
			cx,
			"lesson-review-answer",
			move || answer_review(&app, &id, &of, &payload),
			move |page, result, cx| {
				let (closed, line) = match result {
					Ok(Ok(ReviewReply::Done | ReviewReply::Next(_))) => return,
					Ok(Ok(ReviewReply::NotOpen | ReviewReply::UnknownLesson)) => (true, NO_LONGER_OPEN),
					Ok(Ok(ReviewReply::NotAnAnswer)) => (false, "Your review answer wasn't accepted. Try again."),
					Err(why) | Ok(Err(why)) => {
						eprintln!("[lesson] answer_review failed: {why}");
						(false, "Couldn't save your review answer.")
					}
				};
				if page.frame.upgrade().is_some_and(|frame| frame.read(cx).place() == Place::SavedLesson(chat_id)) {
					page.give_back_review(&asked, closed, line, cx);
				} else if !closed {
					// The learner has left the chat, and coming back asks the question anew with no line.
					page.push_notice(line.to_owned(), true, cx);
				}
			},
		);
		task.detach();
	}

	/// Skips the open From earlier question via `gs_services::turns::review::skip_review`.
	pub(crate) fn skip_review(&mut self, cx: &mut Context<Self>) {
		let of = match &self.waits {
			Waits::Asking(asking) => asking.question.review_of().cloned(),
			Waits::Nothing(_) => None,
		};
		let Some(of) = of else { return };
		self.waits = Waits::Nothing(None);
		self.waits_changed = Some(Moment::now(cx));
		self.sync_writing_box(cx);
		cx.notify();
		self.send_skip_review(of, true, cx);
	}

	/// Closes an open plain-chat review when the learner sends a chat message instead of answering it.
	/// An answered one stays until its answer is in the record.
	pub(super) fn dismiss_idle_review(&mut self, cx: &mut Context<Self>) {
		let of = match &self.waits {
			Waits::Asking(asking) if asking.sent.is_none() => asking.question.review_of().cloned(),
			_ => None,
		};
		let Some(of) = of else { return };
		self.waits = Waits::Nothing(None);
		self.waits_changed = Some(Moment::now(cx));
		self.sync_writing_box(cx);
		self.send_skip_review(of, false, cx);
	}

	/// Reads the record again once a question from earlier is gone, so a question of the teacher's
	/// that waited behind it shows, or else the next one from earlier.
	fn read_what_waits(&mut self, cx: &mut Context<Self>) {
		if let Some(chat_id) = self.chat_id.clone() {
			self.reload_chat(chat_id, cx);
		}
	}

	fn send_skip_review(&mut self, of: Json, refresh_after: bool, cx: &mut Context<Self>) {
		let Some(app) = self.app.clone() else { return };
		let Some(chat_id) = self.chat_id.clone() else { return };
		let id = chat_id.to_string();
		let task = bridge::read(
			cx,
			"lesson-review-skip",
			move || skip_review(&app, &id, &of),
			move |page, result, cx| {
				if page.chat_id.as_ref() != Some(&chat_id) {
					return;
				}
				if let Err(why) | Ok(Err(why)) = result {
					eprintln!("[lesson] skip_review failed: {why}");
				}
				if refresh_after {
					page.read_what_waits(cx);
				}
			},
		);
		task.detach();
	}

	/// Whether the "Why?" fold of the answered card `key` is open.
	pub(crate) fn is_why_open(&self, key: &SharedString) -> bool {
		self.homework.open_whys.contains(key)
	}

	/// Toggles the "Why?" explanation fold on the answered From earlier card `key`.
	pub(crate) fn toggle_review_why(&mut self, key: SharedString, cx: &mut Context<Self>) {
		if !self.homework.open_whys.remove(&key) {
			self.homework.open_whys.insert(key);
		}
		cx.notify();
	}
}
