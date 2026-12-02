//! What the learner ticked while its save is out: deadlines marked done or undone or moved to
//! another day, and outlines answered. Each tick is laid over every read of the deadlines until a read begun after its save
//! answered lands, which holds it by then. A save that fails takes its tick back and leaves the
//! words that say so. A deadline's tick also keeps the moment its move starts from, which every
//! page that draws the deadline reads.

use gpui_kit::SharedString;

use gs_core::contracts::space::due_at;

use super::deadlines::Deadlines;
use crate::motion::moment::Moment;

#[derive(Clone, Debug, Default)]
pub(crate) struct Ticks {
	/// Each deadline the learner changed, in the order changed.
	deadlines: Vec<Tick>,
	/// The outlines and corner gaps answered, by key, while they are laid over the reads.
	waved: Vec<(SharedString, Laid)>,
	/// Overdue deadlines answered "Not yet", by deadline id, while laid over the reads.
	not_yet: Vec<(SharedString, Laid)>,
	/// Deadlines moved to another day (YYYY-MM-DD), by deadline id, while laid over the reads.
	moved: Vec<(SharedString, String, Laid)>,
	/// The last save that failed: the deadline's id or the outline's key, and what the page says.
	failure: Option<(SharedString, SharedString)>,
}

#[derive(Clone, Debug)]
struct Tick {
	id: SharedString,
	/// Done at this time, or back to open.
	done_at: Option<i64>,
	moment: Moment,
	laid: Laid,
}

/// How long a tick is laid over the reads of the deadlines.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Laid {
	/// Its save is out.
	Saving,
	/// Its save answered once this many reads had begun; a read begun after holds it.
	Saved(u64),
	/// A read holds it.
	Read,
}

impl Ticks {
	/// Ticks the deadline `id` done at `done_at`, or with none open again, at `moment`. False while
	/// the save of its last tick is still out, so a second press sends nothing.
	pub(crate) fn set_done(&mut self, id: &SharedString, done_at: Option<i64>, moment: Moment) -> bool {
		if self.deadlines.iter().any(|tick| tick.id == *id && tick.laid == Laid::Saving) {
			return false;
		}
		self.failure = None;
		self.deadlines.retain(|tick| tick.id != *id);
		self.deadlines.push(Tick { id: id.clone(), done_at, moment, laid: Laid::Saving });
		true
	}

	/// The outline's answer: it goes from every read until a read holds the answer. False while
	/// its save is out.
	pub(crate) fn wave(&mut self, key: &SharedString) -> bool {
		if self.waved.iter().any(|(waved, _)| waved == key) {
			return false;
		}
		self.failure = None;
		self.waved.push((key.clone(), Laid::Saving));
		true
	}

	/// Overdue deadline answered "Not yet": hidden from overdue prompts until a read holds it.
	pub(crate) fn mark_not_yet(&mut self, id: &SharedString) -> bool {
		if self.not_yet.iter().any(|(asked, _)| asked == id) {
			return false;
		}
		self.failure = None;
		self.not_yet.push((id.clone(), Laid::Saving));
		true
	}

	/// The deadline `id` moved to `day`, keeping its time. False while the save of its last move
	/// is still out.
	pub(crate) fn move_to(&mut self, id: &SharedString, day: &str) -> bool {
		if self.moved.iter().any(|(moved, _, laid)| moved == id && *laid == Laid::Saving) {
			return false;
		}
		self.failure = None;
		self.moved.retain(|(moved, _, _)| moved != id);
		self.moved.push((id.clone(), day.to_owned(), Laid::Saving));
		true
	}

	/// The save of the tick of `id` (a deadline's id or an outline's key) answered once `reads`
	/// reads had begun.
	pub(crate) fn saved(&mut self, id: &str, reads: u64) {
		let lays = self.deadlines.iter_mut().filter(|tick| tick.id == id).map(|tick| &mut tick.laid);
		let waved = self.waved.iter_mut().filter(|(key, _)| key == id).map(|(_, laid)| laid);
		let not_yet = self.not_yet.iter_mut().filter(|(key, _)| key == id).map(|(_, laid)| laid);
		let moved = self.moved.iter_mut().filter(|(key, _, _)| key == id).map(|(_, _, laid)| laid);
		for laid in lays.chain(waved).chain(not_yet).chain(moved) {
			*laid = Laid::Saved(reads);
		}
	}

	/// The save of the tick of `id` failed: the tick is taken back, and `words` say so.
	pub(crate) fn failed(&mut self, id: &SharedString, words: SharedString) {
		self.deadlines.retain(|tick| tick.id != *id);
		self.waved.retain(|(key, _)| key != id);
		self.not_yet.retain(|(key, _)| key != id);
		self.moved.retain(|(key, _, _)| key != id);
		self.failure = Some((id.clone(), words));
	}

	/// The `read`th read of the deadlines landed: a tick whose save answered before it began is in
	/// it.
	pub(crate) fn settle(&mut self, read: u64) {
		let held = |laid: Laid| matches!(laid, Laid::Saved(reads) if reads < read);
		for tick in self.deadlines.iter_mut().filter(|tick| held(tick.laid)) {
			tick.laid = Laid::Read;
		}
		self.waved.retain(|(_, laid)| !held(*laid));
		self.not_yet.retain(|(_, laid)| !held(*laid));
		self.moved.retain(|(_, _, laid)| !held(*laid));
	}

	/// When the deadline `id` was last marked done or undone.
	pub(crate) fn moment(&self, id: &str) -> Option<Moment> {
		self.deadlines.iter().find(|tick| tick.id == id).map(|tick| tick.moment)
	}

	/// Takes the last save failure so the frame can raise a notice for it once.
	pub(crate) fn take_failure(&mut self) -> Option<(SharedString, SharedString)> {
		self.failure.take()
	}

	/// `read` with the ticks no read holds yet laid over it: a deadline marked done moves to the
	/// ones done, with the moment it was ticked, one taken back goes among the open ones by when
	/// it is due, and a waved outline is gone.
	pub(crate) fn over(&self, read: &Deadlines) -> Deadlines {
		let mut lists = read.clone();
		for tick in self.deadlines.iter().filter(|tick| tick.laid != Laid::Read) {
			let (from, to) = if tick.done_at.is_some() { (&mut lists.open, &mut lists.done_today) } else { (&mut lists.done_today, &mut lists.open) };
			if let Some(at) = from.iter().position(|deadline| deadline.id == tick.id) {
				let mut moved = from.remove(at);
				moved.done_at = tick.done_at;
				to.push(moved);
			}
		}
		for (id, day, _) in &self.moved {
			for deadline in lists.open.iter_mut().chain(lists.done_today.iter_mut()).filter(|deadline| deadline.id == *id) {
				deadline.date.clone_from(day);
				deadline.due_ms = due_at(&gs_json::json!({ "date": day, "time": deadline.time }));
			}
		}
		// A day with no due time sorts last, as the services sort it.
		lists.open.sort_by_key(|deadline| deadline.due_ms.unwrap_or(i64::MAX));
		lists.outlines.retain(|outline| !self.waved.iter().any(|(key, _)| *key == outline.key));
		lists.gaps.retain(|gap| !self.waved.iter().any(|(key, _)| key.as_ref() == gap.key.as_str()));
		for (asked, _) in &self.not_yet {
			if !lists.overdue_asked.contains(asked) {
				lists.overdue_asked.push(asked.clone());
			}
		}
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
		assert!(ticks.set_done(&"a".into(), Some(7), moment));
		assert!(!ticks.set_done(&"a".into(), None, moment), "a second press while the save is out sends nothing");
		let lists = ticks.over(&read());
		assert_eq!((ids(&lists.open), ids(&lists.done_today)), (vec!["b", "c"], vec!["d", "a"]));
		assert_eq!(lists.done_today[1].done_at, Some(7), "the tick keeps its time");
		assert!(ticks.moment("a").is_some() && ticks.moment("b").is_none(), "and the moment its move starts from");
		ticks.saved("a", 0);
		assert!(ticks.set_done(&"a".into(), None, moment));
		assert!(ticks.set_done(&"d".into(), None, moment));
		let lists = ticks.over(&read());
		assert_eq!((ids(&lists.open), ids(&lists.done_today)), (vec!["a", "d", "b", "c"], vec![]));
	}

	#[test]
	fn a_move_takes_a_deadline_to_its_new_day_keeping_its_time_until_a_read_holds_it() {
		let mut ticks = Ticks::default();
		let open = [json!({ "id": "a", "date": "2026-12-01", "time": "19:00" }), json!({ "id": "b", "date": "2026-12-03" })];
		let read = Deadlines::from_lists(&open, &[], &[]);
		assert!(ticks.move_to(&"a".into(), "2026-12-05"));
		assert!(!ticks.move_to(&"a".into(), "2026-12-06"), "a second drop while the save is out sends nothing");
		let lists = ticks.over(&read);
		assert_eq!(ids(&lists.open), vec!["b", "a"], "the moved deadline sorts by its new day");
		let moved = &lists.open[1];
		assert_eq!((moved.date.as_str(), moved.time.as_deref()), ("2026-12-05", Some("19:00")));
		assert_eq!(moved.due_ms, gs_base::time::parse_date("2026-12-05T19:00"));
		ticks.saved("a", 2);
		ticks.settle(3);
		assert_eq!(ticks.over(&read).open[0].date, "2026-12-01", "a read begun after the save holds the move, so the read is shown as it is");
		ticks.move_to(&"b".into(), "2026-12-04");
		ticks.failed(&"b".into(), "Couldn't move it. Try again.".into());
		assert_eq!(ticks.over(&read).open[1].date, "2026-12-03", "a failed move is taken back");
	}

	#[gpui_kit::test]
	fn a_tick_stays_laid_until_a_read_begun_after_its_save_lands(cx: &mut gpui_kit::TestAppContext) {
		let moment = cx.update(|cx| Moment::now(cx));
		let mut ticks = Ticks::default();
		ticks.set_done(&"a".into(), Some(7), moment);
		ticks.saved("a", 3);
		ticks.settle(3);
		assert_eq!(ids(&ticks.over(&read()).done_today), vec!["d", "a"], "a read begun before the save answered does not hold it");
		ticks.settle(4);
		assert_eq!(ids(&ticks.over(&read()).done_today), vec!["d"], "a later read holds it, so the read is shown as it is");
		assert!(ticks.moment("a").is_some(), "the moment stays for the move");
	}

	#[gpui_kit::test]
	fn a_failed_save_takes_the_tick_back_and_says_so_until_the_next_tick(cx: &mut gpui_kit::TestAppContext) {
		let moment = cx.update(|cx| Moment::now(cx));
		let mut ticks = Ticks::default();
		ticks.set_done(&"a".into(), Some(7), moment);
		ticks.failed(&"a".into(), "Couldn't mark it done. Try again.".into());
		assert_eq!(ids(&ticks.over(&read()).open), vec!["a", "b", "c"]);
		assert!(ticks.moment("a").is_none(), "no move plays for a tick taken back");
		assert_eq!(ticks.take_failure().map(|(_, words)| words).as_deref(), Some("Couldn't mark it done. Try again."));
		assert!(ticks.take_failure().is_none());
		ticks.failed(&"a".into(), "Couldn't mark it done. Try again.".into());
		ticks.set_done(&"b".into(), Some(8), moment);
		assert!(ticks.take_failure().is_none());
	}

	#[test]
	fn a_waved_outline_is_gone_until_a_read_holds_its_answer() {
		let mut ticks = Ticks::default();
		let mut lists = read();
		lists.outlines.push(super::super::deadlines::Outline { key: "k".into(), space_id: "s".into(), day: "2026-12-04".into(), label: "HW7?".into(), title: "Homework this week?".into(), line: "".into(), answer: "No HW7".into() });
		assert!(ticks.wave(&"k".into()));
		assert!(ticks.over(&lists).outlines.is_empty());
		ticks.saved("k", 1);
		ticks.settle(2);
		assert_eq!(ticks.over(&lists).outlines.len(), 1, "the read is shown as it is");
	}
}
