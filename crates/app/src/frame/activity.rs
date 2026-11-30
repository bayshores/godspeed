//! What Activity lists and when it opens: the open lesson's live turn work, background jobs
//! from `gs_services`, and stay-and-watch requests.

use std::sync::Arc;
#[cfg(all(test, target_os = "macos"))]
use std::time::Duration;

use gpui_kit::{Context, SharedString, Task};
use gs_base::events::EventKind;
use gs_core::session::turn_cause::TurnCause;

use super::Frame;
use crate::bridge;
use crate::derive::lesson::wait_sentence;
use crate::motion::moment::Moment;
use crate::pages::activity::ActivityRow;
use crate::records::lesson::read_work;

impl Frame {
	/// Subscribes Activity to live `LessonWork` and `JobsChanged` events from `gs_services`.
	pub(super) fn watch_activity_events(&self, app: Arc<gs_services::App>, cx: &mut Context<Self>) -> Task<()> {
		let kinds: &'static [EventKind] = &[EventKind::LessonWork, EventKind::JobsChanged];
		let app_for_read = app.clone();
		bridge::on_event(&app.events, kinds, cx, move |frame: &mut Frame, event, cx| {
			if event.kind == EventKind::LessonWork
				&& let Some(chat_id) = event.payload["chatId"].as_str()
				&& frame.lesson.read(cx).chat_id.as_deref() == Some(chat_id)
			{
				let work = read_work(&app_for_read, chat_id);
				let steps = work.steps.into_iter().map(|s| s.text).collect();
				frame.lesson_work(work.live.then_some(work.cause.unwrap_or(TurnCause::Message)), steps, cx);
			}
			if event.kind == EventKind::JobsChanged {
				frame.sync_running_jobs(&app_for_read, cx);
			}
		})
	}

	fn sync_running_jobs(&mut self, app: &Arc<gs_services::App>, cx: &mut Context<Self>) {
		if self.lesson.read(cx).busy() {
			return;
		}
		let running: Vec<SharedString> = app
			.stores
			.jobs
			.list_all_jobs()
			.into_iter()
			.filter(|job| job["status"].as_str() == Some("running"))
			.filter_map(|job| job["activity"].as_str().filter(|l| !l.is_empty()).map(|l| SharedString::from(l.to_owned())))
			.collect();
		let mut kept = std::mem::take(&mut self.watched);
		for label in running {
			let row = ActivityRow::Working(label);
			let number = kept.iter().position(|(_, listed)| *listed == row).map_or_else(|| self.next_row(), |at| kept.remove(at).0);
			self.watched.push((number, row));
		}
		cx.notify();
	}

	/// The lesson's teacher turn, as Activity lists it: while the teacher works, why, then each
	/// step; once it is done, its steps.
	pub(crate) fn lesson_work(&mut self, cause: Option<TurnCause>, steps: Vec<SharedString>, cx: &mut Context<Self>) {
		let teacher = self.feed.read(cx).data().teacher_name();
		let working = cause.map(|cause| ActivityRow::Working(wait_sentence(&teacher, cause, !steps.is_empty()).into()));
		// A row already listed keeps its number, so it does not fade in again.
		let mut kept = std::mem::take(&mut self.watched);
		for row in working.into_iter().chain(steps.into_iter().map(ActivityRow::Step)) {
			let number = kept.iter().position(|(_, listed)| *listed == row).map_or_else(|| self.next_row(), |at| kept.remove(at).0);
			self.watched.push((number, row));
		}
		self._watching = Task::ready(());
		cx.notify();
	}

	/// The number the next row Activity is given goes by.
	fn next_row(&mut self) -> u64 {
		self.rows_added += 1;
		self.rows_added
	}

	/// A "stay and watch" key asked the teacher `asked`: Activity opens by itself and shows the
	/// live request.
	pub(crate) fn stay_and_watch(&mut self, asked: SharedString, cx: &mut Context<Self>) {
		if !self.activity.is_open() {
			self.activity_changed = Some(Moment::now(cx));
		}
		self.activity.watch();
		self.watched.clear();
		let number = self.next_row();
		self.watched.push((number, ActivityRow::Asked(asked)));
		#[cfg(all(test, target_os = "macos"))]
		if self.app.is_none() {
			self._watching = cx.spawn(async move |frame, cx| {
				cx.background_executor().timer(Duration::from_millis(400)).await;
				let _ = frame.update(cx, |frame, cx| {
					let step = frame.next_row();
					frame.watched.push((step, ActivityRow::Step("Read the space".into())));
					cx.notify();
				});
				cx.background_executor().timer(Duration::from_millis(800)).await;
				let _ = frame.update(cx, |frame, cx| {
					let ready = frame.next_row();
					frame.watched.push((ready, ActivityRow::Replied));
					cx.notify();
				});
			});
		}
		cx.notify();
	}

	/// The teacher's key: the learner opens or closes Activity.
	pub(crate) fn toggle_activity(&mut self, cx: &mut Context<Self>) {
		self.activity.toggle();
		self.activity_changed = Some(Moment::now(cx));
		cx.notify();
	}

	/// Activity's close key, or "Hide".
	pub(crate) fn close_activity(&mut self, cx: &mut Context<Self>) {
		self.activity.close();
		self.activity_changed = Some(Moment::now(cx));
		cx.notify();
	}
}
