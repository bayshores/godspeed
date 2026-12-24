//! The helpers a teacher starts inside Codex. Codex runs each one as a thread of its own, which
//! godspeed never opened: this keeps whose helper a thread is, and the turn it runs, so Stop
//! reaches it and its permission questions reach the learner.

use std::collections::HashMap;

#[derive(Default)]
pub(super) struct Helpers {
	/// The thread that started each helper, by the helper's thread id.
	parents: HashMap<String, String>,
	/// The running turn of each thread godspeed did not open. A turn can be told before the item
	/// that says whose helper the thread is.
	turns: HashMap<String, String>,
}

impl Helpers {
	/// The thread and those above it, up to the one no other started.
	fn above<'a>(&'a self, thread: &'a str) -> impl Iterator<Item = &'a str> {
		std::iter::successors(Some(thread), |at| self.parents.get(*at).map(String::as_str))
	}

	/// An item of `thread` names `helper`. The first thread to name it started it; a helper that
	/// writes to one above it names that one too, which makes nobody its helper.
	pub fn link(&mut self, helper: &str, thread: &str) {
		if !self.parents.contains_key(helper) && self.above(thread).all(|at| at != helper) {
			self.parents.insert(helper.to_owned(), thread.to_owned());
		}
	}

	pub fn turn_started(&mut self, thread: &str, turn: String) {
		self.turns.insert(thread.to_owned(), turn);
	}

	pub fn turn_ended(&mut self, thread: &str) {
		self.turns.remove(thread);
	}

	/// godspeed opened `thread` itself, so it is nobody's helper.
	pub fn opened(&mut self, thread: &str) {
		self.parents.remove(thread);
		self.turns.remove(thread);
	}

	/// The turn a helper runs now.
	pub fn turn(&self, helper: &str) -> Option<String> {
		self.turns.get(helper).cloned()
	}

	/// The thread at the top: the one whose helper, or whose helper's helper, `thread` is, or
	/// `thread` itself.
	pub fn root<'a>(&'a self, thread: &'a str) -> &'a str {
		self.above(thread).last().unwrap_or(thread)
	}

	/// Every helper under `root` that runs a turn, with that turn.
	pub fn running(&self, root: &str) -> Vec<(String, String)> {
		self.turns.iter().filter(|(thread, _)| self.root(thread) == root).map(|(thread, turn)| (thread.clone(), turn.clone())).collect()
	}

	/// Forgets every helper under `root` and gives their threads.
	pub fn forget(&mut self, root: &str) -> Vec<String> {
		let helpers: Vec<String> = self.parents.keys().filter(|helper| self.root(helper) == root).cloned().collect();
		for helper in &helpers {
			self.parents.remove(helper);
			self.turns.remove(helper);
		}
		helpers
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn a_helpers_helper_belongs_to_the_thread_at_the_top() {
		let mut helpers = Helpers::default();
		helpers.turn_started("child", "t1".into());
		assert!(helpers.running("top").is_empty(), "nobody has said whose helper it is");
		helpers.link("child", "top");
		helpers.link("grandchild", "child");
		helpers.turn_started("grandchild", "t2".into());
		helpers.link("other", "elsewhere");
		helpers.turn_started("other", "t3".into());
		assert_eq!((helpers.root("grandchild"), helpers.root("top")), ("top", "top"));
		let mut running = helpers.running("top");
		running.sort();
		assert_eq!(running, [("child".to_owned(), "t1".to_owned()), ("grandchild".to_owned(), "t2".to_owned())]);
		helpers.turn_ended("child");
		assert_eq!((helpers.turn("child"), helpers.turn("grandchild")), (None, Some("t2".to_owned())));
		let mut forgotten = helpers.forget("top");
		forgotten.sort();
		assert_eq!(forgotten, ["child", "grandchild"]);
		assert!(helpers.running("top").is_empty());
		assert_eq!(helpers.running("elsewhere").len(), 1);
	}

	#[test]
	fn a_thread_godspeed_opened_is_nobodys_helper() {
		let mut helpers = Helpers::default();
		helpers.link("child", "top");
		helpers.turn_started("child", "t1".into());
		helpers.opened("child");
		assert_eq!(helpers.root("child"), "child");
		assert!(helpers.running("top").is_empty() && helpers.running("child").is_empty());
	}

	#[test]
	fn a_helper_that_writes_to_one_above_it_makes_no_circle() {
		let mut helpers = Helpers::default();
		helpers.link("top", "top");
		helpers.link("child", "top");
		helpers.link("grandchild", "child");
		helpers.link("top", "grandchild");
		helpers.link("child", "grandchild");
		assert_eq!((helpers.root("top"), helpers.root("grandchild")), ("top", "top"));
	}
}
