//! What the learner ticked in the trial, held in memory and never saved: deadlines marked done or
//! undone, and outlines waved off. They are laid over every read of the deadlines, and go with the
//! feed when the sample is switched or the app quits.

use gpui_kit::SharedString;

use super::deadlines::Deadlines;
use crate::motion::moment::Moment;

#[derive(Clone, Debug, Default)]
pub(crate) struct Ticks {
	/// Each deadline the learner changed, in the order changed: done at a time, or back to open,
	/// and the moment of the change, which its move starts from on every page.
	deadlines: Vec<(SharedString, Option<i64>, Moment)>,
	waved: Vec<SharedString>,
}

impl Ticks {
	/// Marks the deadline done at `done_at`, or with none takes that back, at `moment`.
	pub(crate) fn set_done(&mut self, id: &SharedString, done_at: Option<i64>, moment: Moment) {
		self.deadlines.retain(|(ticked, ..)| ticked != id);
		self.deadlines.push((id.clone(), done_at, moment));
	}

	/// When the deadline `id` was last marked done or undone.
	pub(crate) fn moment(&self, id: &str) -> Option<Moment> {
		self.deadlines.iter().find(|(ticked, ..)| ticked == id).map(|(.., moment)| *moment)
	}

	/// The outline's answer: it is not shown again.
	pub(crate) fn wave(&mut self, key: &SharedString) {
		if !self.waved.contains(key) {
			self.waved.push(key.clone());
		}
	}

	/// `read` with the ticks laid over it: a deadline marked done moves to the ones done, with the
	/// moment it was ticked, one taken back goes among the open ones by when it is due, and a waved
	/// outline is gone.
	pub(crate) fn over(&self, read: &Deadlines) -> Deadlines {
		let mut lists = read.clone();
		for (id, done_at, _) in &self.deadlines {
			let (from, to) = if done_at.is_some() { (&mut lists.open, &mut lists.done_today) } else { (&mut lists.done_today, &mut lists.open) };
			if let Some(at) = from.iter().position(|deadline| &deadline.id == id) {
				let mut moved = from.remove(at);
				moved.done_at = *done_at;
				to.push(moved);
			}
		}
		// A day with no due time sorts last, as the services sort it.
		lists.open.sort_by_key(|deadline| deadline.due_ms.unwrap_or(i64::MAX));
		lists.outlines.retain(|outline| !self.waved.contains(&outline.key));
		lists
	}
}

#[cfg(test)]
mod tests {
	use gs_json::json;

	use super::*;

	fn read() -> Deadlines {
		let open = [json!({ "id": "a", "date": "2026-12-01" }), json!({ "id": "b", "date": "2026-12-03" }), json!({ "id": "c" })];
		Deadlines::from_lists(&open, &[json!({ "id": "d", "date": "2026-12-02", "done": true })], &[])
	}

	fn ids(list: &[super::super::deadlines::Deadline]) -> Vec<&str> {
		list.iter().map(|deadline| deadline.id.as_ref()).collect()
	}

	#[gpui_kit::test]
	fn a_tick_moves_a_deadline_to_done_today_and_undo_puts_it_back_in_its_place(cx: &mut gpui_kit::TestAppContext) {
		let moment = cx.update(|cx| Moment::now(cx));
		let mut ticks = Ticks::default();
		ticks.set_done(&"a".into(), Some(7), moment);
		let lists = ticks.over(&read());
		assert_eq!((ids(&lists.open), ids(&lists.done_today)), (vec!["b", "c"], vec!["d", "a"]));
		assert_eq!(lists.done_today[1].done_at, Some(7), "the tick keeps its time");
		assert!(ticks.moment("a").is_some() && ticks.moment("b").is_none(), "and the moment its move starts from");
		ticks.set_done(&"a".into(), None, moment);
		ticks.set_done(&"d".into(), None, moment);
		let lists = ticks.over(&read());
		assert_eq!((ids(&lists.open), ids(&lists.done_today)), (vec!["a", "d", "b", "c"], vec![]));
	}

	#[test]
	fn a_waved_outline_is_gone_from_every_later_read() {
		let mut ticks = Ticks::default();
		let mut lists = read();
		lists.outlines.push(super::super::deadlines::Outline { key: "k".into(), space_id: "s".into(), day: "2026-12-04".into(), label: "HW7?".into(), title: "Homework this week?".into(), line: "".into(), answer: "No HW7".into() });
		ticks.wave(&"k".into());
		assert!(ticks.over(&lists).outlines.is_empty());
	}
}
