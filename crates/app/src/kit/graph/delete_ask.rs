//! The question asked before facts are deleted: every fact by name, what deleting them takes with
//! them, then Cancel and Delete. It grows out of the foot of All facts, or of the fact's panel.

use std::rc::Rc;

use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Entity, ScrollHandle, SharedString, TestSupportExt as _, Window, div, px};

use super::PAGE;
use crate::derive::all_facts::{AskedFact, delete_lines, fact_count};
use crate::kit::keys;
use crate::kit::reg;
use crate::kit::scroll_edges::under_tile_fades;
use crate::kit::words::{Role, Words};
use crate::look::ActiveLook as _;
use crate::pages::graph::{DeleteAsk, GraphPage};
use crate::records::graph::GraphChainRecord;

/// The names scroll past this height, so a long pick keeps Cancel and Delete in view.
const NAMES_MOST: f32 = 168.;

/// The question's lines as last worked out, kept while the graph and the asked facts stay the same.
#[derive(Default)]
struct LinesCache {
	/// The graph's version and the asked facts `lines` was worked out for.
	from: Option<(u64, Rc<Vec<AskedFact>>)>,
	lines: Rc<Vec<SharedString>>,
}

impl LinesCache {
	fn lines(&mut self, version: u64, asked: &Rc<Vec<AskedFact>>, chains: &[GraphChainRecord]) -> Rc<Vec<SharedString>> {
		if self.from.as_ref().is_none_or(|(at, held)| *at != version || !Rc::ptr_eq(held, asked)) {
			self.lines = Rc::new(delete_lines(asked, chains).into_iter().map(SharedString::from).collect());
			self.from = Some((version, Rc::clone(asked)));
		}
		Rc::clone(&self.lines)
	}
}

pub(crate) fn delete_question(page: &Entity<GraphPage>, ask: &DeleteAsk, chains: &[GraphChainRecord], window: &mut Window, cx: &mut App) -> AnyElement {
	let version = page.read(cx).data_version;
	let cache = window.use_keyed_state("graph:delete-lines", cx, |_, _| LinesCache::default());
	let lines = cache.update(cx, |held, _| held.lines(version, &ask.nodes, chains));
	let scroll = window.use_keyed_state("graph:delete-names-scroll", cx, |_, _| ScrollHandle::new()).read(cx).clone();
	let tokens = &cx.look().tokens;
	let n = ask.nodes.len();
	let names = lines
		.iter()
		.enumerate()
		.map(|(i, line)| Words::new(line.clone(), Role::Ui, tokens.text.one).named(PAGE, &format!("delete-name-{i}")).wraps());
	let names = div()
		.id(reg("scroll:graph:delete-names"))
		.w_full()
		.max_h(px(NAMES_MOST))
		.overflow_y_scroll()
		.track_scroll(&scroll)
		.child(v_flex().w_full().gap(px(8.)).children(names))
		.test_support();
	let what = if n == 1 { "This permanently deletes it and every link that names it. This cannot be undone." } else { "This permanently deletes them and every link that names them. This cannot be undone." };
	let error = ask.error.clone().map(|why| Words::new(why, Role::Ui, tokens.error_ink()).named(PAGE, "delete-error").wraps());
	let (cancel_page, go_page) = (page.clone(), page.clone());
	let mut cancel = keys::plain(PAGE, "delete-cancel", "Cancel", cx).disabled(ask.busy);
	let mut go = keys::danger(PAGE, "delete-confirm", if ask.busy { "Deleting" } else { "Delete" }, cx).pending(ask.busy);
	if !ask.busy {
		cancel = cancel.on_click(move |_, _, cx| cancel_page.update(cx, |g, cx| g.cancel_delete(cx)));
		go = go.on_click(move |_, _, cx| go_page.update(cx, |g, cx| g.confirm_delete(cx)));
	}
	v_flex()
		.id(reg("graph:delete-ask"))
		.w_full()
		.p(px(16.))
		.gap(px(8.))
		.child(Words::new(format!("Delete {}?", fact_count(n)), Role::Ui, tokens.text.one).named(PAGE, "delete-title").medium())
		.child(under_tile_fades(names, &scroll, tokens.glass.well.fill).flex_none())
		.child(Words::new(what, Role::Ui, tokens.text.two).named(PAGE, "delete-what").wraps())
		.children(error)
		.child(h_flex().w_full().justify_end().gap(px(8.)).pt(px(4.)).child(cancel).child(go))
		.test_support()
		.into_any_element()
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn the_lines_are_worked_out_again_only_when_the_graph_or_the_asked_facts_change() {
		let fact = |id: &str, name: &str| AskedFact { id: id.to_owned(), name: name.to_owned(), space: None };
		let mut asked = Rc::new(vec![fact("cond", "Conditional probability"), fact("bayes", "Bayes' rule")]);
		let chains = [GraphChainRecord { premises: vec!["cond".into()], conclusion: "bayes".into() }];
		let mut cache = LinesCache::default();
		let first = cache.lines(1, &asked, &chains);
		assert_eq!(first[0].as_str(), "Conditional probability, which Bayes' rule builds on");
		assert!(Rc::ptr_eq(&first, &cache.lines(1, &asked, &chains)), "a redraw worked the lines out again");

		let changed = cache.lines(2, &asked, &[]);
		assert_eq!(changed[0].as_str(), "Conditional probability", "a chain gone while the question is open is still named");
		// A fact leaves the question as the page takes it out, with the graph unchanged.
		Rc::make_mut(&mut asked).retain(|fact| fact.id != "cond");
		let left = cache.lines(2, &asked, &[]);
		assert_eq!((left.len(), left[0].as_str()), (1, "Bayes' rule"));
	}
}
