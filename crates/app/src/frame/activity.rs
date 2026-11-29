//! What Activity lists and when it opens: the lesson's teacher turn, and the scripted teacher's
//! rows after a stay-and-watch key.

use gpui_kit::{Context, SharedString, Task};
use gs_core::session::turn_cause::TurnCause;

use super::Frame;
use crate::derive::lesson::wait_sentence;
use crate::motion::moment::Moment;
use crate::pages::activity::ActivityRow;
use crate::trial::teacher::{play_timeline, watch};

impl Frame {
	/// The lesson's teacher turn, as Activity lists it: while the teacher works, why, then each
	/// step; once it is done, its steps. A stay-and-watch timeline still playing stops.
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

	/// A "stay and watch" key asked the teacher `asked`: Activity opens by itself, and the scripted
	/// teacher's rows land in it one by one.
	pub(crate) fn stay_and_watch(&mut self, asked: SharedString, cx: &mut Context<Self>) {
		if !self.activity.is_open() {
			self.activity_changed = Some(Moment::now(cx));
		}
		self.activity.watch();
		self.watched.clear();
		self._watching = play_timeline(watch(asked).into(), cx, |frame: &mut Self, row, cx| {
			let number = frame.next_row();
			frame.watched.push((number, row));
			cx.notify();
		});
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
