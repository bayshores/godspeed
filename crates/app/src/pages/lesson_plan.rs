//! Study plan End, immediate Undo, and Resume actions for `LessonPage`, plus its floating Undo
//! notice lifecycle.

use std::rc::Rc;

use gpui_kit::{Context, SharedString, Window};

use super::lesson::{Block, FixturePausedPlan, LessonPage, Waits};
use super::lesson_next::NextKey;
use crate::bridge;
use crate::kit::notice::NoticeSpec;
use crate::kit::popup::OnAction;
use crate::motion::moment::Moment;

impl LessonPage {
	/// Ends the active study plan after confirmation in `LessonDialogKind::EndPlan`, then shows a
	/// 6-second floating Undo notice. Keeps plan steps intact in fixture mode so Undo and Resume
	/// mirror disk behavior.
	pub(super) fn run_end_plan(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		if self.ending_plan {
			return;
		}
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
			self.show_plan_ended_notice(chat_id, Vec::new(), cx);
			cx.notify();
			return;
		};
		let Some(chat_id) = self.chat_id.clone() else { return };
		if let Some(modal) = &mut self.panels.dialog {
			modal.busy = true;
			modal.error = None;
		}
		self.ending_plan = true;
		let (id, expected, window_handle) = (chat_id.to_string(), chat_id.clone(), window.window_handle());
		let task = bridge::read(
			cx,
			"end-chat-plan",
			move || gs_services::turns::chats::end_chat_plan(&app, &id),
			move |page, result, cx| {
				page.ending_plan = false;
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
							page.show_plan_ended_notice(expected, added_ids, cx);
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
	pub(crate) fn undo_end_plan(&mut self, expected: SharedString, added_ids: Vec<String>, cx: &mut Context<Self>) {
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
		let id = expected.to_string();
		bridge::read(
			cx,
			"undo-end-chat-plan",
			move || gs_services::turns::chats::undo_end_chat_plan(&app, &id, &added_ids),
			move |page, result, cx| {
				page.resuming_plan = false;
				match result.and_then(|res| res) {
					Ok(()) => {
						if page.chat_id.as_ref() == Some(&expected) {
							page.reload_chat(expected, cx);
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
				blocks.push(Block::Aside(SharedString::from("Plan resumed")));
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

	fn show_plan_ended_notice(&mut self, chat_id: SharedString, added_ids: Vec<String>, cx: &mut Context<Self>) {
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
		let app = self.app.clone();
		let undo_chat_id = chat_id.clone();
		let undo_frame = self.frame.clone();
		let undo: OnAction = Rc::new(move |_, cx| {
			let same_chat = page
				.upgrade()
				.is_some_and(|p| p.read(cx).chat_id.as_ref() == Some(&undo_chat_id) || p.read(cx).app.is_none());
			if same_chat && let Some(p) = page.upgrade() {
				p.update(cx, |p, cx| p.undo_end_plan(undo_chat_id.clone(), added_ids.clone(), cx));
			} else if let Some(app) = app.clone() {
				undo_end_plan_in_background(app, undo_chat_id.clone(), added_ids.clone(), undo_frame.clone(), cx);
			}
		});
		let page_for_id = cx.entity().downgrade();
		cx.defer(move |cx| {
			let id = frame.update(cx, |frame, cx| {
				if let Some(old) = prev_notice {
					frame.dismiss_notice(old, cx);
				}
				frame.notify_notice(NoticeSpec { space_color, words: "Study plan ended.".into(), error: false, undo: Some(undo) }, cx)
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

fn undo_end_plan_in_background(
	app: std::sync::Arc<gs_services::App>,
	chat_id: SharedString,
	added_ids: Vec<String>,
	frame: gpui_kit::WeakEntity<crate::frame::Frame>,
	cx: &mut gpui_kit::App,
) {
	let cid = chat_id.to_string();
	cx.spawn(async move |cx| {
		let res = cx
			.background_executor()
			.spawn(async move { gs_services::turns::chats::undo_end_chat_plan(&app, &cid, &added_ids) })
			.await;
		let Err(why) = res else { return };
		eprintln!("[lesson] couldn't undo end plan for {chat_id}: {why}");
		let Some(frame) = frame.upgrade() else { return };
		frame.update(cx, |frame, cx| {
			let _ = frame.notify_notice(NoticeSpec { space_color: None, words: why.into(), error: true, undo: None }, cx);
		});
	})
	.detach();
}
