//! Study plan End, immediate Undo, and Resume actions for `LessonPage`, plus its floating Undo
//! notice lifecycle.

use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::{Context, SharedString, Window};

use super::lesson::{Block, FixturePausedPlan, LessonPage, Waits};
use super::lesson_next::NextKey;
use crate::bridge;
use crate::kit::notice::{NoticeKey, NoticeSpec};
use crate::kit::popup::OnAction;
use crate::motion::moment::Moment;
use crate::records::lesson_items::PLAN_RESUMED_LINE;
use crate::view_state::QuestionDraft;

impl LessonPage {
	/// Ends the active study plan after confirmation in `LessonDialogKind::EndPlan`, then shows a
	/// 6-second floating Undo notice. Keeps plan steps intact in fixture mode so Undo and Resume
	/// mirror disk behavior.
	pub(super) fn run_end_plan(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		if self.busy() || self.sending {
			if let Some(modal) = &mut self.panels.dialog {
				modal.error = Some(SharedString::from("Wait for the current reply to finish before ending the plan."));
			}
			cx.notify();
			return;
		}
		if !self.plan_running || self.unsorted() {
			if let Some(modal) = &mut self.panels.dialog {
				modal.open.close(window, cx);
			}
			cx.notify();
			return;
		}
		// Going on drops what failed, and a pick kept for Try again with it, as the go-ahead does.
		self.failure = None;
		let Some(app) = self.app.clone() else {
			if let Some(modal) = &mut self.panels.dialog {
				modal.open.close(window, cx);
			}
			self.plan_running = false;
			let mut prev_waits = None;
			let mut pushed_skipped = false;
			if matches!(&self.waits, Waits::Asking(_) | Waits::Nothing(Some(NextKey::Go(_)))) {
				let prev = std::mem::replace(&mut self.waits, Waits::Nothing(None));
				if let Waits::Asking(asking) = &prev {
					pushed_skipped = self.push_optimistic_skipped(asking, cx);
				}
				prev_waits = Some(prev);
				self.waits_changed = Some(Moment::now(cx));
				self.let_go_of_view();
			}
			self.fixture_paused_plan = Some(FixturePausedPlan { prev_waits, pushed_skipped });
			let blocks = Rc::make_mut(&mut self.blocks);
			for block in blocks.iter_mut() {
				if let Block::PlanEnded { can_resume, .. } = block {
					*can_resume = false;
				}
			}
			let at = blocks.len();
			blocks.push(Block::PlanEnded { id: SharedString::from(format!("plan-ended-{at}")), can_resume: true });
			self.moves.arrivals.came([at], Moment::now(cx));
			self.following = true;
			self.homework.scrolled_up = false;
			self.sync_writing_box(cx);
			let chat_id = self.chat_id.clone().unwrap_or_default();
			self.show_plan_ended_notice(chat_id, Vec::new(), Vec::new(), cx);
			cx.notify();
			return;
		};
		let Some(chat_id) = self.chat_id.clone() else { return };
		// Before the end closes its question, whose draft goes with it.
		let begun = self.begun_answers(cx);
		if let Some(modal) = &mut self.panels.dialog {
			modal.busy = true;
			modal.error = None;
		}
		let (id, expected, window_handle) = (chat_id.to_string(), chat_id.clone(), window.window_handle());
		let task = bridge::read(
			cx,
			"end-chat-plan",
			move || gs_services::turns::chats::end_chat_plan(&app, &id),
			move |page, result, cx| {
				match result.and_then(|ended| ended) {
					Ok(added_ids) => {
						if let Some(modal) = &mut page.panels.dialog {
							modal.busy = false;
							let _ = window_handle.update(cx, |_, window, cx| modal.open.close(window, cx));
						}
						if !added_ids.is_empty() {
							if page.chat_id.as_ref() == Some(&expected) {
								page.following = true;
								page.homework.scrolled_up = false;
								page.reload_chat(expected.clone(), cx);
							}
							page.show_plan_ended_notice(expected, added_ids, begun, cx);
						}
						cx.notify();
					}
					Err(why) => {
						eprintln!("[lesson] couldn't end plan: {why}");
						if let Some(modal) = &mut page.panels.dialog {
							modal.busy = false;
							modal.error = Some(SharedString::from(why));
						}
						cx.notify();
					}
				}
			},
		);
		if let Some(modal) = &mut self.panels.dialog {
			modal._task = task;
		}
		cx.notify();
	}

	/// Undoes an immediate `end_chat_plan` from the floating Undo notice, restoring the plan and
	/// any check it just dismissed when nothing landed since, or falling back to `resume_chat_plan`.
	/// `begun` holds the answers the learner had begun. It also works from another chat or page.
	fn undo_end_plan(&mut self, expected: SharedString, added_ids: Vec<String>, begun: Vec<(SharedString, QuestionDraft)>, cx: &mut Context<Self>) {
		if let Some(app) = self.app.clone()
			&& self.chat_id.as_ref() != Some(&expected)
		{
			self.take_plan_end_back(app, expected, added_ids, begun, cx);
			return;
		}
		self.plan_ended_notice = None;
		if self.resuming_plan || self.plan_running || self.unsorted() {
			return;
		}
		if self.busy() || self.sending {
			self.push_notice("Wait for the current reply to finish before resuming the plan.".to_owned(), true, cx);
			return;
		}
		self.failure = None;
		let Some(app) = self.app.clone() else {
			if matches!(self.blocks.last(), Some(Block::PlanEnded { can_resume: true, .. }))
				&& let Some(paused) = self.fixture_paused_plan.take()
			{
				let blocks = Rc::make_mut(&mut self.blocks);
				blocks.pop();
				if paused.pushed_skipped && matches!(blocks.last(), Some(Block::Answered(_))) {
					blocks.pop();
				}
				self.moves.arrivals.trim(blocks.len());
				if let Some(prev_waits) = paused.prev_waits {
					self.waits = prev_waits;
					self.waits_changed = Some(Moment::now(cx));
					self.let_go_of_view();
				}
				self.plan_running = true;
				self.sync_writing_box(cx);
				self.refresh_frame(cx);
				cx.notify();
				return;
			}
			self.resume_plan(cx);
			return;
		};
		self.resuming_plan = true;
		cx.notify();
		self.take_plan_end_back(app, expected, added_ids, begun, cx);
	}

	/// Takes the end of `chat_id`'s plan back on disk, whether or not that chat is open, and puts the
	/// answers `begun` before it back under their questions.
	fn take_plan_end_back(&mut self, app: Arc<gs_services::App>, chat_id: SharedString, added_ids: Vec<String>, begun: Vec<(SharedString, QuestionDraft)>, cx: &mut Context<Self>) {
		let id = chat_id.to_string();
		bridge::read(
			cx,
			"undo-end-chat-plan",
			move || gs_services::turns::chats::undo_end_chat_plan(&app, &id, &added_ids),
			move |page, result, cx| {
				let open = page.chat_id.as_ref() == Some(&chat_id);
				if open {
					page.resuming_plan = false;
				}
				match result.and_then(|res| res) {
					Ok(()) => {
						for answer in begun {
							page.put_answer_back(&chat_id, answer, cx);
						}
						// Last, for it replaces a load that read the ended plan, which would drop the answers.
						if open {
							page.reload_chat(chat_id, cx);
						}
					}
					Err(why) => {
						eprintln!("[lesson] couldn't undo end plan: {why}");
						page.push_notice(why, true, cx);
					}
				}
				cx.notify();
			},
		)
		.detach();
	}

	/// Resumes the paused study plan from the inline `"Study plan ended"` card.
	pub(crate) fn resume_plan(&mut self, cx: &mut Context<Self>) {
		self.dismiss_plan_ended_notice(cx);
		if self.busy() || self.sending || self.resuming_plan || self.plan_running || self.unsorted() || self.plan_steps.is_empty() {
			return;
		}
		self.failure = None;
		let Some(app) = self.app.clone() else {
			self.fixture_paused_plan = None;
			self.plan_running = true;
			let blocks = Rc::make_mut(&mut self.blocks);
			if matches!(blocks.last(), Some(Block::PlanEnded { can_resume: true, .. })) {
				blocks.pop();
				self.moves.arrivals.trim(blocks.len());
			} else {
				for block in blocks.iter_mut() {
					if let Block::PlanEnded { can_resume, .. } = block {
						*can_resume = false;
					}
				}
				let at = blocks.len();
				blocks.push(Block::Aside(SharedString::from(PLAN_RESUMED_LINE)));
				self.moves.arrivals.came([at], Moment::now(cx));
			}
			self.sync_writing_box(cx);
			self.refresh_frame(cx);
			cx.notify();
			return;
		};
		let Some(chat_id) = self.chat_id.clone() else { return };
		self.resuming_plan = true;
		cx.notify();
		let (id, expected) = (chat_id.to_string(), chat_id);
		bridge::read(
			cx,
			"resume-chat-plan",
			move || gs_services::turns::chats::resume_chat_plan(&app, &id),
			move |page, result, cx| {
				page.resuming_plan = false;
				match result.and_then(|res| res) {
					Ok(()) => {
						if page.chat_id.as_ref() == Some(&expected) {
							page.reload_chat(expected, cx);
						}
					}
					Err(why) => {
						eprintln!("[lesson] couldn't resume plan: {why}");
						page.push_notice(why, true, cx);
					}
				}
				cx.notify();
			},
		)
		.detach();
	}

	fn dismiss_plan_ended_notice(&mut self, cx: &mut Context<Self>) {
		let Some(notice_id) = self.plan_ended_notice.take() else { return };
		if let Some(frame) = self.frame.upgrade() {
			cx.defer(move |cx| frame.update(cx, |frame, cx| frame.dismiss_notice(notice_id, cx)));
		}
	}

	fn show_plan_ended_notice(&mut self, chat_id: SharedString, added_ids: Vec<String>, begun: Vec<(SharedString, QuestionDraft)>, cx: &mut Context<Self>) {
		let Some(frame) = self.frame.upgrade() else { return };
		let space_color = self.space.as_ref().and_then(|space_id| {
			self.feed
				.read(cx)
				.data()
				.spaces
				.ready()?
				.iter()
				.find(|s| &s.id == space_id)
				.map(|s| s.color_index)
		});
		let prev_notice = self.plan_ended_notice.take();
		let page = cx.entity().downgrade();
		let undo_chat_id = chat_id.clone();
		let undo: OnAction = Rc::new(move |_, cx| {
			let Some(page) = page.upgrade() else { return };
			page.update(cx, |page, cx| page.undo_end_plan(undo_chat_id.clone(), added_ids.clone(), begun.clone(), cx));
		});
		let page_for_id = cx.entity().downgrade();
		cx.defer(move |cx| {
			let id = frame.update(cx, |frame, cx| {
				if let Some(old) = prev_notice {
					frame.dismiss_notice(old, cx);
				}
				frame.notify_notice(NoticeSpec { space_color, words: "Study plan ended.".into(), error: false, key: Some(NoticeKey { label: "Undo".into(), act: undo }) }, cx)
			});
			if let Some(page) = page_for_id.upgrade() {
				page.update(cx, |page, _| {
					if page.chat_id.as_ref() == Some(&chat_id) || page.app.is_none() {
						page.plan_ended_notice = Some(id);
					}
				});
			}
		});
	}
}
