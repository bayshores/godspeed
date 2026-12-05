//! Graph-fact picking for the unified Study composer (`"Start from facts"`): loads propositions
//! from the active space's Knowledge Graph and manages the modal picker and picked fact list.

use std::rc::Rc;

use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::{AppContext as _, Context, Entity, ScrollHandle, SharedString, Subscription, Task, Window};
use gs_json::{Json, json};
use gs_services::graph::graph::graph_view;

use super::ask::AskPage;
use crate::bridge;
use crate::kit::dialog;

/// One proposition picked from a space's Knowledge Graph.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct FactPick {
	pub(crate) id: SharedString,
	pub(crate) name: SharedString,
	pub(crate) statement: SharedString,
}

impl FactPick {
	pub(crate) fn to_json(&self) -> Json {
		json!({ "id": self.id.as_ref(), "name": self.name.as_ref(), "statement": self.statement.as_ref() })
	}
}

/// Graph facts and picker dialog state owned by `AskPage`.
pub(crate) struct AskFacts {
	pub(crate) loaded_space: Option<SharedString>,
	pub(crate) facts: Rc<[FactPick]>,
	pub(crate) version: u64,
	pub(crate) picks: Vec<FactPick>,
	pub(crate) picker: Option<dialog::Open>,
	pub(crate) query: Entity<InputState>,
	pub(crate) scroll: ScrollHandle,
	pub(crate) _load: Task<()>,
	pub(crate) _query_sub: Subscription,
}

impl AskFacts {
	pub(crate) fn new(window: &mut Window, cx: &mut Context<AskPage>) -> Self {
		let query = cx.new(|cx| InputState::new(window, cx).placeholder("Filter facts by name or statement"));
		let _query_sub = cx.subscribe(&query, |_, _, event: &InputEvent, cx| {
			if matches!(event, InputEvent::Change) {
				cx.notify();
			}
		});
		Self {
			loaded_space: None,
			facts: Rc::from([]),
			version: 0,
			picks: Vec::new(),
			picker: None,
			query,
			scroll: ScrollHandle::new(),
			_load: Task::ready(()),
			_query_sub,
		}
	}
}

impl AskPage {
	/// Reloads graph propositions for `space` (`None` loads the unspaced graph), clearing picked
	/// facts whenever switching spaces.
	pub(crate) fn reload_facts(&mut self, space: Option<SharedString>, cx: &mut Context<Self>) {
		if self.facts.loaded_space != space {
			self.facts.loaded_space = space.clone();
			self.facts.facts = Rc::from([]);
			self.facts.version = self.facts.version.wrapping_add(1);
			self.facts.picks.clear();
			self.facts.picker = None;
		}
		let Some(app) = self.app.clone() else { return };
		let scope = space.as_ref().map(ToString::to_string);
		self.facts._load = bridge::read(
			cx,
			"study-graph-facts",
			move || graph_view(&app, scope.as_deref()),
			move |page, result, cx| {
				if page.facts.loaded_space != space {
					return;
				}
				match result {
					Ok(Ok(snapshot)) => {
						page.facts.facts = Rc::from(parse_graph_facts(&snapshot));
						page.facts.version = page.facts.version.wrapping_add(1);
						cx.notify();
					}
					Ok(Err(why)) | Err(why) => {
						eprintln!("[study] couldn't load graph facts: {why}");
					}
				}
			},
		);
	}

	pub(crate) fn open_picker(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		if self.facts.picker.as_ref().is_some_and(|open| !open.closing()) {
			return;
		}
		let back_to = window.focused(cx).unwrap_or_else(|| cx.focus_handle());
		self.facts.picker = Some(dialog::Open::new(back_to, window, cx));
		self.facts.query.update(cx, |input, cx| {
			input.set_value("", window, cx);
			input.focus(window, cx);
		});
		cx.notify();
	}

	pub(crate) fn close_picker(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		if let Some(open) = &mut self.facts.picker {
			open.close(window, cx);
			cx.notify();
		}
	}

	pub(crate) fn is_picker_open(&self) -> bool {
		self.facts.picker.as_ref().is_some_and(|open| !open.closing())
	}

	pub(crate) fn prune_picker(&mut self, window: &mut Window, cx: &mut Context<Self>) {
		if self.facts.picker.as_ref().is_some_and(|open| open.gone(window, cx)) {
			self.facts.picker = None;
		}
	}

	pub(crate) fn toggle_pick(&mut self, fact: FactPick, cx: &mut Context<Self>) {
		if let Some(pos) = self.facts.picks.iter().position(|p| p.id == fact.id) {
			self.facts.picks.remove(pos);
		} else {
			self.facts.picks.push(fact);
		}
		cx.notify();
	}

	pub(crate) fn clear_picks(&mut self, cx: &mut Context<Self>) {
		if !self.facts.picks.is_empty() {
			self.facts.picks.clear();
			cx.notify();
		}
	}
}

/// Parses graph propositions from `gs_services::graph::graph::graph_view` JSON.
pub(crate) fn parse_graph_facts(snapshot: &Json) -> Vec<FactPick> {
	let mut facts: Vec<FactPick> = snapshot["nodes"]
		.items()
		.iter()
		.filter_map(|node| {
			let id = node["id"].as_str()?.trim();
			let name = node["name"].as_str()?.trim();
			if id.is_empty() || name.is_empty() {
				return None;
			}
			let statement = node["statement"].as_str().unwrap_or_default().trim();
			Some(FactPick {
				id: SharedString::from(id.to_owned()),
				name: SharedString::from(name.to_owned()),
				statement: SharedString::from(statement.to_owned()),
			})
		})
		.collect();
	facts.sort_by_key(|a| a.name.to_lowercase());
	facts
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn parse_graph_facts_sorts_by_name_and_skips_blank_nodes() {
		let snap = json!({
			"nodes": [
				{ "id": "n2", "name": "Z-test", "statement": "Normal approximation." },
				{ "id": "", "name": "Missing id", "statement": "" },
				{ "id": "n1", "name": "Bayes' rule", "statement": "P(A|B) = P(B|A)P(A)/P(B)." }
			]
		});
		let facts = parse_graph_facts(&snap);
		assert_eq!(facts.len(), 2);
		assert_eq!(facts[0].name.as_ref(), "Bayes' rule");
		assert_eq!(facts[1].name.as_ref(), "Z-test");
	}
}
