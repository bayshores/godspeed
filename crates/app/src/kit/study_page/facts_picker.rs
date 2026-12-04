//! `"Start from facts"` modal dialog built on `kit::dialog::draw`: filters graph propositions and
//! toggles selection with crisp `2 px` checkboxes on the dialog surface.

use std::collections::HashSet;
use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::{Icon, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, SharedString, TestSupportExt as _, Window, div, px};

use crate::kit::dialog::{self, Card};
use crate::kit::field::field;
use crate::kit::keys::{Key, KeyKind};
use crate::kit::scroll_edges::{SCROLL_GUTTER, with_edge_fades};
use crate::kit::words::{Role, Words};
use crate::kit::{ctl, reg};
use crate::look::ActiveLook as _;
use crate::pages::study::{FactPick, StudyModel, StudyPage};

const DIALOG_WIDTH: f32 = 560.;
const LIST_HEIGHT: f32 = 340.;
const LIST_GAP: f32 = 4.;
const CULL_THRESHOLD: usize = 40;
const CULL_OVERSCAN: f32 = 240.;

#[derive(Clone, Copy, Debug, PartialEq)]
struct VisibleSlice {
	start: usize,
	end: usize,
	top_spacer: f32,
	bottom_spacer: f32,
}

fn estimate_fact_row_height(fact: &FactPick) -> f32 {
	let name_lines = fact.name.len().max(1).div_ceil(56) as f32;
	let stmt_h = if fact.statement.is_empty() {
		0.0
	} else {
		let lines = fact.statement.len().max(1).div_ceil(62) as f32;
		2.0 + lines * 20.0
	};
	16.0 + name_lines * 22.0 + stmt_h
}

/// Computes the visible `[start, end)` row range and spacer heights for a vertical stack with `gap`.
/// Spacer heights subtract one `gap` when adjacent to rendered rows so `v_flex().gap(gap)` keeps
/// the exact total height and row positions.
fn visible_slice(heights: &[f32], gap: f32, vis_top: f32, vis_bot: f32) -> VisibleSlice {
	let n = heights.len();
	if n == 0 {
		return VisibleSlice { start: 0, end: 0, top_spacer: 0.0, bottom_spacer: 0.0 };
	}
	let mut y = 0.0f32;
	let mut start = n;
	let mut end = 0usize;
	let mut start_y = 0.0f32;
	let mut end_y = 0.0f32;
	for (i, &h) in heights.iter().enumerate() {
		let row_top = y;
		let row_bot = y + h;
		if row_bot >= vis_top && row_top <= vis_bot {
			if start == n {
				start = i;
				start_y = row_top;
			}
			end = i + 1;
			end_y = row_bot;
		}
		y = row_bot + if i + 1 < n { gap } else { 0.0 };
	}
	let total = y;
	if start == n {
		return VisibleSlice { start: n, end: n, top_spacer: total, bottom_spacer: 0.0 };
	}
	let top_spacer = if start > 0 { (start_y - gap).max(0.0) } else { 0.0 };
	let bottom_spacer = if end < n { (total - end_y - gap).max(0.0) } else { 0.0 };
	VisibleSlice { start, end, top_spacer, bottom_spacer }
}

type FactsKey = (u64, Option<SharedString>, usize, Option<SharedString>, Option<SharedString>);

#[derive(Default)]
struct PickerFilterCache {
	facts_key: Option<FactsKey>,
	lower: Vec<(String, String)>,
	query: Option<String>,
	matched: Rc<Vec<usize>>,
}

fn cached_filtered_indices(
	facts: &[FactPick],
	facts_key: FactsKey,
	query_text: &str,
	window: &mut Window,
	cx: &mut App,
) -> Option<Rc<Vec<usize>>> {
	let cache = window.use_keyed_state("study:facts-picker-cache", cx, |_, _| PickerFilterCache::default());
	if query_text.is_empty() {
		return None;
	}
	let needs_lower = cache.read(cx).facts_key.as_ref() != Some(&facts_key);
	let needs_match = needs_lower || cache.read(cx).query.as_deref() != Some(query_text);
	if !needs_match {
		return Some(Rc::clone(&cache.read(cx).matched));
	}
	if needs_lower {
		let lower: Vec<(String, String)> = facts.iter().map(|f| (f.name.to_lowercase(), f.statement.to_lowercase())).collect();
		cache.update(cx, |st, _| {
			st.facts_key = Some(facts_key);
			st.lower = lower;
			st.query = None;
		});
	}
	let matched: Rc<Vec<usize>> = Rc::new(
		cache
			.read(cx)
			.lower
			.iter()
			.enumerate()
			.filter_map(|(idx, (name, stmt))| (name.contains(query_text) || stmt.contains(query_text)).then_some(idx))
			.collect(),
	);
	cache.update(cx, |st, _| {
		st.query = Some(query_text.to_owned());
		st.matched = Rc::clone(&matched);
	});
	Some(matched)
}

fn picker_list_body(
	page: &gpui_kit::Entity<StudyPage>,
	facts: &[FactPick],
	filtered: Option<&[usize]>,
	picked_ids: &HashSet<SharedString>,
	scroll: &gpui_kit::ScrollHandle,
	cx: &App,
) -> AnyElement {
	let tokens = &cx.look().tokens;
	let bar = tokens.bar;
	let total_shown = filtered.map_or(facts.len(), <[usize]>::len);
	if total_shown == 0 {
		return div()
			.w_full()
			.py(px(24.))
			.child(Words::new("No facts match.", Role::Body, bar.muted).named("study", "facts-empty"))
			.into_any_element();
	}
	let fact_at = |at: usize| -> Option<&FactPick> {
		match filtered {
			Some(indices) => indices.get(at).and_then(|&idx| facts.get(idx)),
			None => facts.get(at),
		}
	};
	let rows: Vec<AnyElement> = if total_shown > CULL_THRESHOLD {
		let heights: Vec<f32> = (0..total_shown).map(|at| fact_at(at).map_or(44.0, estimate_fact_row_height)).collect();
		let scrolled = (-f32::from(scroll.offset().y)).max(0.0);
		let raw_h = f32::from(scroll.bounds().size.height);
		let view_h = if raw_h > 1.0 { raw_h } else { LIST_HEIGHT };
		let slice = visible_slice(&heights, LIST_GAP, (scrolled - CULL_OVERSCAN).max(0.0), scrolled + view_h + CULL_OVERSCAN);
		let mut out = Vec::with_capacity(slice.end.saturating_sub(slice.start) + 2);
		if slice.top_spacer > 0.0 {
			out.push(div().w_full().h(px(slice.top_spacer)).flex_none().into_any_element());
		}
		for at in slice.start..slice.end {
			if let Some(fact) = fact_at(at) {
				out.push(fact_row(page, fact, at, picked_ids.contains(&fact.id), cx));
			}
		}
		if slice.bottom_spacer > 0.0 {
			out.push(div().w_full().h(px(slice.bottom_spacer)).flex_none().into_any_element());
		}
		out
	} else {
		(0..total_shown)
			.filter_map(|at| {
				let fact = fact_at(at)?;
				Some(fact_row(page, fact, at, picked_ids.contains(&fact.id), cx))
			})
			.collect()
	};
	let region = div()
		.id(reg("scroll:study:facts"))
		.w_full()
		.max_h(px(LIST_HEIGHT))
		.overflow_y_scroll()
		.track_scroll(scroll)
		.child(v_flex().w_full().gap(px(LIST_GAP)).children(rows))
		.test_support();
	with_edge_fades(region, scroll, tokens.dialog.fill).mr(px(-SCROLL_GUTTER)).into_any_element()
}

/// Renders the FactsPicker dialog over the Study page while open or closing.
pub(crate) fn facts_picker_dialog(model: &StudyModel, window: &mut Window, cx: &mut App) -> Option<AnyElement> {
	let page = model.page.clone();
	let (open, query_entity, query_text, picked_ids, scroll, facts_key) = {
		let state = page.read(cx);
		let open = state.picker.clone()?;
		let query_text = state.picker_query.read(cx).value().trim().to_lowercase();
		let picked_ids: HashSet<SharedString> = state.picks.iter().map(|p| p.id.clone()).collect();
		let facts_key = (
			state.facts_version,
			state.space.clone(),
			model.facts.len(),
			model.facts.first().map(|f| f.id.clone()),
			model.facts.last().map(|f| f.id.clone()),
		);
		(open, state.picker_query.clone(), query_text, picked_ids, state.picker_scroll.clone(), facts_key)
	};

	let width = dialog::width(px(DIALOG_WIDTH), window, cx);
	let search = field("study", "facts-search", &query_entity, None, window, cx);
	let filtered_indices = cached_filtered_indices(&model.facts, facts_key, &query_text, window, cx);
	let list_body = picker_list_body(&page, &model.facts, filtered_indices.as_deref().map(Vec::as_slice), &picked_ids, &scroll, cx);
	let bar = cx.look().tokens.bar;

	let count_words = match picked_ids.len() {
		0 => SharedString::from("Pick facts to focus this lesson."),
		1 => SharedString::from("1 fact picked"),
		n => SharedString::from(format!("{n} facts picked")),
	};
	let clear_btn = (!picked_ids.is_empty()).then(|| {
		let clear_page = page.clone();
		dialog::quiet_key("study", "picker-clear", "Clear", cx).on_click(move |_, _, cx| clear_page.update(cx, StudyPage::clear_picks))
	});
	let done_page = page.clone();
	let done_btn = dialog::main_key("study", "picker-done", "Done", cx).on_click(move |_, window, cx| done_page.update(cx, |p, cx| p.close_picker(window, cx)));

	let count_role = if picked_ids.is_empty() { Role::Ui } else { Role::Count };
	let foot = h_flex()
		.w_full()
		.items_center()
		.gap(px(8.))
		.child(div().flex_1().min_w_0().child(Words::new(count_words, count_role, bar.muted).named("study", "picker-count").cut()))
		.children(clear_btn)
		.child(done_btn);

	let body = v_flex().w_full().gap(px(12.)).child(search).child(list_body).child(foot).into_any_element();
	let card = Card { name: "facts-picker", title: SharedString::from("Start from facts"), width, body };
	let close_page = page.clone();
	let close = move |window: &mut Window, cx: &mut App| close_page.update(cx, |p, cx| p.close_picker(window, cx));
	Some(dialog::draw(&open, card, close, window, cx))
}

fn fact_row(page: &gpui_kit::Entity<StudyPage>, fact: &FactPick, at: usize, checked: bool, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let bar = tokens.bar;
	let (fill, mark) = if checked {
		(bar.ink, Some(Icon::new(IconName::Check).size(px(12.)).text_color(bar.fill)))
	} else {
		(bar.border, None)
	};
	let checkbox = div()
		.size(px(18.))
		.mt(px(2.))
		.flex_none()
		.flex()
		.items_center()
		.justify_center()
		.rounded(tokens.radius.mark_key)
		.bg(fill)
		.children(mark);
	let stmt = (!fact.statement.is_empty()).then(|| Words::new(fact.statement.clone(), Role::Ui, bar.muted).named("study", &format!("fact-stmt-{at}")).wraps());
	let words = v_flex()
		.flex_1()
		.min_w_0()
		.gap(px(2.))
		.child(Words::new(fact.name.clone(), Role::Section, bar.ink).named("study", &format!("fact-name-{at}")).wraps())
		.children(stmt);
	let (p, chosen) = (page.clone(), fact.clone());
	Key::new(ctl("study", &format!("fact-{at}")), KeyKind::Bar)
		.fill(if checked { bar.hover } else { bar.card })
		.w_full()
		.px(px(12.))
		.py(px(8.))
		.gap(px(10.))
		.items_start()
		.corner(tokens.radius.row)
		.child(checkbox)
		.child(words)
		.on_click(move |_, _, cx| p.update(cx, |page, cx| page.toggle_pick(chosen.clone(), cx)))
		.into_any_element()
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn visible_slice_preserves_total_height_and_covers_every_row_across_scroll() {
		let heights: Vec<f32> = (0..120).map(|i| if i % 3 == 0 { 64.0 } else { 44.0 }).collect();
		let gap = LIST_GAP;
		let total: f32 = heights.iter().sum::<f32>() + (heights.len() - 1) as f32 * gap;
		let mut covered = vec![false; heights.len()];

		let mut scroll_y = 0.0f32;
		while scroll_y <= total {
			let slice = visible_slice(&heights, gap, (scroll_y - 120.0).max(0.0), scroll_y + LIST_HEIGHT + 120.0);
			assert!(slice.start <= slice.end && slice.end <= heights.len());
			let mut rendered_count = 0usize;
			let mut sum = 0.0f32;
			if slice.top_spacer > 0.0 {
				sum += slice.top_spacer;
				rendered_count += 1;
			}
			for (i, &h) in heights[slice.start..slice.end].iter().enumerate() {
				covered[slice.start + i] = true;
				sum += h;
				rendered_count += 1;
			}
			if slice.bottom_spacer > 0.0 {
				sum += slice.bottom_spacer;
				rendered_count += 1;
			}
			let rebuilt = sum + rendered_count.saturating_sub(1) as f32 * gap;
			assert!((rebuilt - total).abs() < 0.01, "scroll {scroll_y}: expected {total}, got {rebuilt} ({slice:?})");
			scroll_y += 200.0;
		}
		assert!(covered.iter().all(|&seen| seen), "every row must appear during a full scroll");
	}
}
