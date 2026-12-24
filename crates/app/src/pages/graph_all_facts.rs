//! The All facts sheet's actions on `GraphPage`: opening and closing it, picking facts, sorting,
//! and the question before picked facts, or the fact in the panel, are deleted.

use std::collections::HashSet;
use std::rc::Rc;

use gpui_kit::{Context, Window, px};
use gs_services::graph::graph::{DeleteNodesOutcome, delete_graph_nodes};

use super::graph::{AskedFrom, DeleteAsk, GraphPage};
use crate::bridge;
use crate::derive::all_facts::{AskedFact, FactSort, delete_stopped};
use crate::kit::dialog;
use crate::motion::scroll;
use crate::records::graph::GraphData;

impl GraphPage {
	/// Whether the All facts sheet is open and not leaving.
	pub(crate) fn all_facts_open(&self) -> bool {
		self.all_facts.as_ref().is_some_and(|open| !open.closing())
	}

	/// Opens the All facts sheet over the Graph at its list's top, its search cleared.
	pub(crate) fn open_all_facts(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		if self.all_facts_open() || !self.data.ready().is_some_and(|d| d.can_list_facts()) {
			return;
		}
		if !self.facts_search.read(cx).value().is_empty() {
			self.facts_search.update(cx, |input, cx| input.set_value("", window, cx));
		}
		self.facts_query.clear();
		scroll::place(&self.facts_scroll, px(0.));
		// The panel's question goes, unless its delete is running and still has to say how it went.
		self.drop_panel_ask();
		let back_to = window.focused(cx).unwrap_or_else(|| cx.focus_handle());
		self.all_facts = Some(dialog::Open::new(back_to, window, cx));
		cx.notify();
	}

	/// The sheet's own question, if it is asking one.
	pub(crate) fn all_facts_ask(&self) -> Option<&DeleteAsk> {
		self.delete_ask.as_ref().filter(|ask| ask.from == AskedFrom::AllFacts)
	}

	/// Closes the sheet; a question it was asking goes with it, unless its delete is running.
	pub(crate) fn close_all_facts(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		if self.all_facts_ask().is_some_and(|ask| ask.busy) {
			return;
		}
		if self.all_facts_ask().is_some() {
			self.delete_ask = None;
		}
		if let Some(open) = &mut self.all_facts {
			open.close(window, cx);
		}
		cx.notify();
	}

	/// Esc or a press outside the sheet: the question goes first, then the sheet.
	pub(crate) fn all_facts_back(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		if self.all_facts_ask().is_some() {
			self.cancel_delete(cx);
		} else {
			self.close_all_facts(window, cx);
		}
	}

	/// Closes the sheet once its facts are all gone, through its leave so focus goes back, and drops
	/// it once that has played.
	pub(crate) fn sweep_all_facts(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		if self.all_facts_open() && self.data.ready().is_some_and(|d| !d.can_list_facts()) {
			self.close_all_facts(window, cx);
		}
		if self.all_facts.as_ref().is_some_and(|open| open.gone(window, cx)) {
			self.all_facts = None;
			cx.notify();
		}
	}

	/// Unfolds or folds one chat's or file's facts.
	pub(crate) fn toggle_group(&mut self, key: String, cx: &mut Context<Self>) {
		let open = Rc::make_mut(&mut self.open_groups);
		if !open.remove(&key) {
			open.insert(key);
		}
		cx.notify();
	}

	/// Picks `ids`, or lets them go, and nothing else: a fact's press never picks what it builds on.
	pub(crate) fn set_picked(&mut self, ids: Vec<String>, pick: bool, cx: &mut Context<Self>) {
		let picked = Rc::make_mut(&mut self.picked_facts);
		for id in ids {
			if pick {
				picked.insert(id);
			} else {
				picked.remove(&id);
			}
		}
		cx.notify();
	}

	pub(crate) fn clear_picked_facts(&mut self, cx: &mut Context<Self>) {
		self.picked_facts = Rc::default();
		cx.notify();
	}

	pub(crate) fn sort_facts(&mut self, sort: FactSort, cx: &mut Context<Self>) {
		self.fact_sort = sort;
		cx.notify();
	}

	/// Asks before the picked facts are deleted, naming each.
	pub(crate) fn ask_delete_picked(&mut self, cx: &mut Context<Self>) {
		let Some(data) = self.data.ready() else { return };
		let nodes: Vec<(String, String)> = data.facts.iter().filter(|f| !data.fact_is_sketched(f) && self.picked_facts.contains(f.id.as_ref())).map(|f| (f.id.to_string(), f.name.to_string())).collect();
		self.ask_delete(nodes, AskedFrom::AllFacts, cx);
	}

	/// Asks before `nodes`, each `(id, name)`, are deleted, each in the space it is in now; never
	/// while a delete is running, whose answer still has to land on its own question.
	pub(crate) fn ask_delete(&mut self, nodes: Vec<(String, String)>, from: AskedFrom, cx: &mut Context<Self>) {
		if nodes.is_empty() || self.delete_ask.as_ref().is_some_and(|ask| ask.busy) {
			return;
		}
		let nodes = Rc::new(nodes.into_iter().map(|(id, name)| AskedFact { space: self.home_of(&id).map(|space| space.to_string()), id, name }).collect());
		self.delete_ask = Some(DeleteAsk { nodes, from, busy: false, error: None });
		cx.notify();
	}

	/// The panel moved to another fact or topic, or All facts opened over it: a question it was
	/// asking goes, unless its delete is already running and still has to say how it went.
	pub(super) fn drop_panel_ask(&mut self) {
		if self.delete_ask.as_ref().is_some_and(|ask| ask.from == AskedFrom::Panel && !ask.busy) {
			self.delete_ask = None;
		}
	}

	/// Keeps the facts: the question goes, unless the delete is already running.
	pub(crate) fn cancel_delete(&mut self, cx: &mut Context<Self>) {
		if self.delete_ask.as_ref().is_some_and(|ask| !ask.busy) {
			self.delete_ask = None;
			cx.notify();
		}
	}

	/// Deletes the facts the question names, through the services.
	pub(crate) fn confirm_delete(&mut self, cx: &mut Context<Self>) {
		let Some(ask) = self.delete_ask.as_mut().filter(|ask| !ask.busy) else { return };
		// Each fact is deleted in the space it was in when asked; All spaces mixes them.
		let homes: Vec<(String, Option<String>)> = ask.nodes.iter().map(|fact| (fact.id.clone(), fact.space.clone())).collect();
		ask.busy = true;
		ask.error = None;
		cx.notify();
		let Some(app) = self.app.clone() else {
			self.delete_in_fixture(homes.into_iter().map(|(id, _)| id).collect(), cx);
			return;
		};
		let asked: Vec<String> = homes.iter().map(|(id, _)| id.clone()).collect();
		// Detached, so its answer lands even once the learner is on another page or in another space.
		bridge::read(cx, "delete-graph-nodes", move || delete_graph_nodes(&app, &homes), move |page, result, cx| page.finish_delete(&asked, result, cx)).detach();
	}

	/// The headless tests have no services: the delete is applied to the fixture in memory.
	fn delete_in_fixture(&mut self, ids: Vec<String>, cx: &mut Context<Self>) {
		if let Some(mut next) = self.data.ready().map(|d| GraphData::clone(d)) {
			let dead: HashSet<&str> = ids.iter().map(String::as_str).collect();
			next.facts.retain(|f| !dead.contains(f.id.as_ref()));
			for t in &mut next.topics {
				t.members.retain(|m| !dead.contains(m.as_ref()));
			}
			next.topics.retain(|t| !t.members.is_empty());
			if let Some(snap) = &mut next.snapshot {
				snap.propositions.retain(|p| !dead.contains(p.id.as_ref()));
				snap.chains.retain(|c| !dead.contains(c.conclusion.as_ref()) && !c.premises.iter().any(|p| dead.contains(p.as_ref())));
			}
			self.apply_data(next, cx);
		}
		self.finish_delete(&ids, Ok(DeleteNodesOutcome { deleted: ids.clone(), error: None }), cx);
	}

	fn forget_deleted(&mut self, ids: &[String]) {
		if ids.iter().any(|id| self.picked_facts.contains(id)) {
			Rc::make_mut(&mut self.picked_facts).retain(|id| !ids.contains(id));
		}
		for id in ids {
			if self.selected_fact.as_deref() == Some(id.as_str()) {
				self.selected_fact = None;
			}
		}
	}

	/// The answer of the delete of `asked`: what went leaves the question, so a second try sends
	/// only what is left, and a stop partway says how many went and how many are left. Leaving the
	/// Graph drops the question, so an error then is a notice, and a question asked since is left
	/// alone, its own delete running or not.
	pub(crate) fn finish_delete(&mut self, asked: &[String], result: Result<DeleteNodesOutcome, String>, cx: &mut Context<Self>) {
		let (went, error) = match result {
			Ok(outcome) => (outcome.deleted, outcome.error),
			Err(why) => (Vec::new(), Some(why)),
		};
		self.forget_deleted(&went);
		let own = self.delete_ask.as_ref().is_some_and(|ask| ask.busy && ask.nodes.iter().map(|fact| &fact.id).eq(asked));
		if !went.is_empty() {
			self.reload(cx);
		}
		let Some(why) = error else {
			if own {
				self.delete_ask = None;
			}
			cx.notify();
			return;
		};
		if let Some(ask) = self.delete_ask.as_mut().filter(|_| own) {
			Rc::make_mut(&mut ask.nodes).retain(|fact| !went.contains(&fact.id));
			ask.busy = false;
			ask.error = Some(if went.is_empty() { why } else { delete_stopped(went.len(), ask.nodes.len(), &why) }.into());
		} else {
			self.say_error(format!("Couldn't finish deleting from the Graph. {why}"), cx);
		}
		cx.notify();
	}
}
