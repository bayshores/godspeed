//! The question asked before facts are deleted: every fact by name, what deleting them takes with
//! them, then Cancel and Delete. It grows out of the foot of All facts, or of the fact's panel.

use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Entity, TestSupportExt as _, div, px};

use super::PAGE;
use crate::derive::all_facts::{delete_lines, fact_count};
use crate::kit::keys;
use crate::kit::reg;
use crate::kit::words::{Role, Words};
use crate::look::ActiveLook as _;
use crate::pages::graph::{DeleteAsk, GraphPage};
use crate::records::graph::GraphChainRecord;

/// The names scroll past this height, so a long pick keeps Cancel and Delete in view.
const NAMES_MOST: f32 = 168.;

pub(crate) fn delete_question(page: &Entity<GraphPage>, ask: &DeleteAsk, chains: &[GraphChainRecord], cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let n = ask.nodes.len();
	let names = delete_lines(&ask.nodes, chains)
		.into_iter()
		.enumerate()
		.map(|(i, line)| Words::new(line, Role::Ui, tokens.text.one).named(PAGE, &format!("delete-name-{i}")).wraps());
	let what = if n == 1 { "This permanently deletes it and every link that names it. This cannot be undone." } else { "This permanently deletes them and every link that names them. This cannot be undone." };
	let error = ask.error.clone().map(|why| Words::new(why, Role::Ui, tokens.status.wrong).named(PAGE, "delete-error").wraps());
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
		.child(div().id(reg("scroll:graph:delete-names")).w_full().max_h(px(NAMES_MOST)).overflow_y_scroll().child(v_flex().w_full().gap(px(8.)).children(names)))
		.child(Words::new(what, Role::Ui, tokens.text.two).named(PAGE, "delete-what").wraps())
		.children(error)
		.child(h_flex().w_full().justify_end().gap(px(8.)).pt(px(4.)).child(cancel).child(go))
		.test_support()
		.into_any_element()
}
