//! Ask's `"Try asking"` starter tiles, the `"All ideas"` key that unfolds every group, and what a
//! picked idea does.

use std::rc::Rc;

use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, TestSupportExt as _, Window, div, px};

use crate::derive::ideas::IdeaGroup;
use crate::kit::ask::PAGE;
use crate::kit::keys::{self, Key, KeyKind};
use crate::kit::ideas_card::{OnIdea, idea_rows};
use crate::kit::marks::square;
use crate::kit::words::{Role, Words};
use crate::kit::{ctl, reg};
use crate::look::ActiveLook as _;
use crate::motion::glide::glide;
use crate::derive::ideas::Starter;
use crate::motion::swap::Swap;
use crate::pages::ask::AskModel;

/// Renders `"Try asking"` with `"All ideas"` across from it, the starter lines as tiles (three to a
/// row when `wide`, each naming the new chat's space), then every group once unfolded. The tiles
/// swap when the space or the lines change.
pub(super) fn try_asking(model: &AskModel, wide: bool, window: &mut Window, cx: &mut App) -> AnyElement {
	let askable = model.health.askable;
	let tokens = &cx.look().tokens;
	let head = Words::new(format!("Or ask {}", model.teacher), Role::Title, tokens.text.one).named(PAGE, "try-asking-head");

	// "All ideas" goes once it has unfolded every group under it.
	let open = model.all_ideas_open;
	let all_key = (!open).then(|| {
		let ask = model.ask.clone();
		keys::plain(PAGE, "all-ideas", "All ideas", cx).on_click(move |_, _, cx| ask.update(cx, |page, cx| page.open_all_ideas(cx)))
	});
	let head_row = h_flex().w_full().items_center().justify_between().gap(px(12.)).child(head).children(all_key);

	let shown = model.starters.clone();
	let swap = window.use_keyed_state("study:starters-swap", cx, |_, _| Swap::new(shown.clone()));
	let moves = cx.look().moves.next;
	let drawn = swap.update(cx, |swap, cx| {
		if *swap.shown() == shown { swap.renew(shown.clone()) } else { swap.swap_to(shown.clone(), cx) }
		swap.drawn(moves, window, cx)
	});
	let per_row = if wide { 3 } else { 1 };
	let tiles: Vec<AnyElement> = drawn.content.iter().enumerate().map(|(at, starter)| starter_tile(model, at, starter, cx)).collect();
	let mut rows = Vec::new();
	let mut tiles = tiles.into_iter().peekable();
	while tiles.peek().is_some() {
		let row: Vec<AnyElement> = tiles.by_ref().take(per_row).collect();
		let blanks = per_row - row.len();
		rows.push(h_flex().w_full().items_stretch().gap(px(8.)).children(row).children((0..blanks).map(|_| div().flex_1())).into_any_element());
	}
	let tiles_el = v_flex().w_full().gap(px(8.)).relative().left(drawn.off.0).top(drawn.off.1).opacity(drawn.opacity).children(rows);

	let groups = if open { idea_groups_view(model, &model.all_ideas, wide, cx) } else { v_flex().w_full().into_any_element() };
	v_flex()
		.id(reg("study:try-asking"))
		.w_full()
		.gap(px(12.))
		.when(!askable, |el| el.opacity(0.45))
		.child(head_row)
		.child(tiles_el)
		.child(glide("study:all-ideas", groups, window, cx))
		.test_support()
		.into_any_element()
}

/// One starter line as a tile: the line, and under it the space it is about when not already
/// named in the prompt (omitted entirely when the learner has no spaces).
fn starter_tile(model: &AskModel, at: usize, starter: &Starter, cx: &App) -> AnyElement {
	let (ask, picked, askable) = (model.ask.clone(), starter.clone(), model.health.askable);
	let line = &starter.line;
	let tokens = &cx.look().tokens;
	let space = starter.space.as_ref().and_then(|id| model.known.iter().find(|space| &space.id == id));
	let note_row = match space {
		Some(space) if !line.as_ref().contains(space.name.as_ref()) => Some(
			h_flex()
				.gap(px(8.))
				.items_center()
				.child(square(space.color_index, cx))
				.child(Words::new(space.name.clone(), Role::Small, tokens.text.two).italic().named(PAGE, &format!("starter-{at}-space")).cut()),
		),
		None if !model.open.is_empty() => Some(h_flex().child(Words::new("All spaces", Role::Small, tokens.text.two).italic().named(PAGE, &format!("starter-{at}-space")))),
		_ => None,
	};
	Key::new(ctl(PAGE, &format!("starter-{at}")), KeyKind::Flat)
		.fill(tokens.surface.hover)
		.flex_1()
		.min_w_0()
		.h_auto()
		.px(px(16.))
		.py(px(14.))
		.corner(tokens.radius.row)
		.child(
			v_flex()
				.w_full()
				.min_w_0()
				.gap(px(6.))
				.child(Words::new(line.clone(), Role::Section, tokens.text.one).named(PAGE, &format!("starter-{at}")).wraps())
				.children(note_row),
		)
		.on_click(move |_, _, cx| {
			if askable {
				ask.update(cx, |page, cx| page.send_starter(picked.clone(), cx));
			}
		})
		.into_any_element()
}

/// What a picked idea does on Ask: sends its line, while the agent can run.
pub(super) fn send_idea(model: &AskModel) -> OnIdea {
	let (ask, askable) = (model.ask.clone(), model.health.askable);
	Rc::new(move |line, _, cx| {
		if askable {
			ask.update(cx, |page, cx| page.send_line(line, cx));
		}
	})
}

fn idea_groups_view(model: &AskModel, groups: &[IdeaGroup], two_col: bool, cx: &App) -> AnyElement {
	let on_pick = send_idea(model);
	let sections: Vec<AnyElement> = groups
		.iter()
		.enumerate()
		.map(|(g_idx, group)| {
			let rows = idea_rows(PAGE, (group, g_idx), (None, "fold"), &on_pick, cx);
			let tokens = &cx.look().tokens;
			v_flex()
				.flex_1()
				.min_w_0()
				.gap(px(6.))
				.child(Words::new(group.name.clone(), Role::Section, tokens.text.one).named(PAGE, &format!("fold-group-{g_idx}")))
				.child(v_flex().w_full().gap(px(4.)).children(rows))
				.into_any_element()
		})
		.collect();
	if two_col && sections.len() > 1 {
		let mut rows = Vec::new();
		let mut iter = sections.into_iter();
		while let Some(first) = iter.next() {
			if let Some(second) = iter.next() {
				rows.push(h_flex().w_full().items_start().gap(px(16.)).child(first).child(second).into_any_element());
			} else {
				rows.push(h_flex().w_full().items_start().gap(px(16.)).child(first).child(div().flex_1()).into_any_element());
			}
		}
		v_flex().w_full().pt(px(16.)).gap(px(16.)).children(rows).into_any_element()
	} else {
		v_flex().w_full().pt(px(16.)).gap(px(16.)).children(sections).into_any_element()
	}
}
