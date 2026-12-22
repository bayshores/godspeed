//! "From earlier" review question lifecycle (loading, marker hydration, answering, skipping,
//! and explanation toggle) for `LessonPage`.

use gpui_kit::{Context, SharedString};
use gs_json::Json;
use gs_services::turns::review::{ReviewReply, answer_review, next_review, skip_review};

use super::lesson::{Asking, LessonPage, Waits};
use super::lesson_state::{Failed, TryAgain};
use crate::bridge;
use crate::derive::lesson::Verdict;
use crate::kit::lesson::review::from_earlier_row;
use crate::motion::moment::Moment;
use crate::pages::Place;
use crate::records::lesson_questions::review_pending_question;

impl LessonPage {
	/// Checks `gs_services::turns::review::next_review` for an open From earlier question when no
	/// teacher question is pending. Never opens the wide book by itself.
	pub(super) fn refresh_review(&mut self, chat_id: SharedString, cx: &mut Context<Self>) {
		let Some(app) = self.app.clone() else { return };
		if matches!(&self.waits, Waits::Asking(asking) if !asking.question.is_review()) {
			return;
		}
		let id = chat_id.to_string();
		let task = bridge::read(
			cx,
			"lesson-review-next",
			move || next_review(&app, &id),
			move |page, result, cx| {
				if page.chat_id.as_ref() != Some(&chat_id) {
					return;
				}
				if matches!(&page.waits, Waits::Asking(asking) if !asking.question.is_review()) {
					return;
				}
				match result {
					Ok(Ok(ReviewReply::Next(Some(raw)))) => {
						if let Some(question) = review_pending_question(&raw) {
							let already = matches!(&page.waits, Waits::Asking(a) if a.question.tool_call_id == question.tool_call_id);
							if !already {
								let mut asking = Asking::new(question);
								asking.opened = Some(Moment::now(cx));
								page.waits = Waits::Asking(Box::new(asking));
								page.waits_changed = Some(Moment::now(cx));
								page.sync_writing_box(cx);
								cx.notify();
							}
						}
					}
					Ok(Ok(_)) => {}
					Ok(Err(why)) | Err(why) => eprintln!("[lesson] could not load review question for {chat_id}: {why}"),
				}
			},
		);
		task.detach();
	}

	/// Hydrates a settled From earlier card from the persisted `review` marker so server-computed
	/// `kept` sentences and source marks appear as soon as `RecordChanged` reloads the lesson.
	pub(super) fn hydrate_review_marker(&mut self, reviews: &[Json]) {
		let Waits::Asking(asking) = &mut self.waits else { return };
		let Some(of) = asking.question.review_of() else { return };
		let want = (of["chatId"].as_str(), of["toolCallId"].as_str());
		if let Some(found) = reviews.iter().rev().find(|d| (d["of"]["chatId"].as_str(), d["of"]["toolCallId"].as_str()) == want) {
			asking.review_row = Some(Box::new(from_earlier_row(found)));
		}
	}

	/// A From earlier answer was not saved. Its card opens again, or goes with a question that is
	/// `closed`, and the line says why. The line has no key, since the card sends the answer.
	fn give_back_review(&mut self, of: &Json, closed: bool, line: &'static str, cx: &mut Context<Self>) {
		if let Waits::Asking(asking) = &mut self.waits
			&& asking.question.review_of() == Some(of)
		{
			if closed {
				self.waits = Waits::Nothing(None);
				self.waits_changed = Some(Moment::now(cx));
			} else {
				asking.sent = None;
				asking.review_row = None;
				asking.judged = None;
			}
		}
		self.failure = Some(Failed { line: line.into(), again: TryAgain::Nothing });
		self.sync_writing_box(cx);
		cx.notify();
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
		let review_key = SharedString::from(format!(
			"review:{}:{}",
			of["chatId"].as_str().unwrap_or_default(),
			of["toolCallId"].as_str().unwrap_or_default()
		));
		if let Waits::Asking(asking) = &mut self.waits {
			asking.review_row = Some(Box::new(row));
			asking.judged = Some(Moment::now(cx));
		}
		// The line about an answer that was not saved goes as the learner answers again.
		if self.failure.as_ref().is_some_and(|failed| !failed.has_key()) {
			self.failure = None;
		}
		self.play_verdict_sound(review_key, review_verdict, cx);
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
					Ok(Ok(ReviewReply::NotOpen | ReviewReply::UnknownLesson)) => (true, "That question from earlier is no longer open."),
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

	/// Closes an idle plain-chat review when the learner sends a chat message instead of answering it.
	pub(super) fn dismiss_idle_review(&mut self, cx: &mut Context<Self>) {
		let (is_review, unanswered_of) = match &self.waits {
			Waits::Asking(asking) if asking.question.is_review() => {
				(true, asking.sent.is_none().then(|| asking.question.review_of().cloned()).flatten())
			}
			_ => (false, None),
		};
		if !is_review {
			return;
		}
		self.waits = Waits::Nothing(None);
		self.waits_changed = Some(Moment::now(cx));
		self.sync_writing_box(cx);
		if let Some(of) = unanswered_of {
			self.send_skip_review(of, false, cx);
		}
	}

	fn send_skip_review(&mut self, of: Json, refresh_after: bool, cx: &mut Context<Self>) {
		let Some(app) = self.app.clone() else { return };
		let Some(chat_id) = self.chat_id.clone() else { return };
		let id = chat_id.to_string();
		let next_id = chat_id.clone();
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
					return;
				}
				if refresh_after {
					page.refresh_review(next_id, cx);
				}
			},
		);
		task.detach();
	}

	/// Toggles the "Why?" explanation fold on a settled From earlier review card.
	pub(crate) fn toggle_review_why(&mut self, cx: &mut Context<Self>) {
		if let Waits::Asking(asking) = &mut self.waits {
			asking.why_open = !asking.why_open;
			cx.notify();
		}
	}
}
