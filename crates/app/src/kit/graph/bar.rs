//! Graph page's quiet top action strip (Find + No-space Add files) and pinned foot line
//! (topic & fact counts, All-facts trigger, Find match status, and in-view counts + Whole space).

use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, SharedString, TestSupportExt as _, Window, div, px};

use super::PAGE;
use crate::derive::graph::{FindMatches, InView};
use crate::kit::field::on_page;
use crate::kit::keys::{self, Key, KeyKind};
use crate::kit::pixel_icon::{PixelGlyph, PixelIcon};
use crate::kit::words::{Role, Words};
use crate::kit::{ctl, reg};
use crate::look::ActiveLook as _;
use crate::pages::graph::GraphModel;

/// Quiet top strip inside the Graph page: Find toggle / Find input and, on No space, Add files.
pub(crate) fn top_strip(model: &GraphModel, has_facts: bool, pad_x: gpui_kit::Pixels, window: &mut Window, cx: &mut App) -> Option<AnyElement> {
	let show_import = model.scope.is_none() && !model.find_open;
	if !has_facts && !show_import && model.import_errors.is_empty() {
		return None;
	}
	let find_box = (has_facts && model.find_open).then(|| div().w(px(260.)).max_w_full().child(on_page(PAGE, "find-field", &model.find_input, None, window, cx)));
	let tokens = &cx.look().tokens;
	let mut row = h_flex().id(reg("graph:bar")).w_full().max_w(tokens.size.page_max_w).mx_auto().min_h(px(36.)).px(pad_x).pt(px(12.)).pb(px(4.)).items_center().justify_end().gap(px(8.)).test_support();

	if has_facts {
		if let Some(box_el) = find_box {
			let close_page = model.page.clone();
			let close_key = keys::icon(PAGE, "find-close", PixelGlyph::Close, "Close find", cx).on_click(move |_, window, cx| close_page.update(cx, |g, cx| g.close_find(window, cx)));
			row = row.child(h_flex().items_center().gap(px(6.)).child(box_el).child(close_key));
		} else {
			let open_page = model.page.clone();
			let find_key = Key::new(ctl(PAGE, "find"), KeyKind::Flat)
				.h(tokens.size.bar_key)
				.px(px(10.))
				.gap(px(6.))
				.tip("Find a topic or fact")
				.child(PixelIcon::new(PixelGlyph::Search).color(tokens.text.two))
				.child(Words::new("Find", Role::Ui, tokens.text.two).upright().named(PAGE, "find-label"))
				.on_click(move |_, window, cx| open_page.update(cx, |g, cx| g.toggle_find(window, cx)));
			row = row.child(find_key);
		}
	}

	if show_import {
		let import_page = model.page.clone();
		let label: SharedString = if model.importing { "Adding…".into() } else { "Add files".into() };
		let mut key = Key::new(ctl(PAGE, "import-notes"), KeyKind::Plain)
			.h(tokens.size.bar_key)
			.px(px(12.))
			.child(Words::new(label, Role::Key, tokens.text.one).named(PAGE, "import-notes-label"));
		if model.importing {
			key = key.opacity(0.5);
		} else {
			key = key.on_click(move |_, _, cx| import_page.update(cx, |g, cx| g.pick_import_notes(cx)));
		}
		row = row.child(key);
	}

	if model.import_errors.is_empty() {
		return Some(row.into_any_element());
	}
	let errs: Vec<AnyElement> = model
		.import_errors
		.iter()
		.enumerate()
		.map(|(i, err)| Words::new(err.clone(), Role::Ui, tokens.status.wrong).named(PAGE, &format!("import-err-{i}")).wraps().into_any_element())
		.collect();
	Some(
		v_flex()
			.w_full()
			.gap(px(4.))
			.child(row)
			.child(v_flex().w_full().px(pad_x).gap(px(2.)).children(errs))
			.into_any_element(),
	)
}

/// Pinned foot line at the bottom of the Graph page (topic/fact counts, All facts, Whole space).
pub(crate) fn foot_bar(
	model: &GraphModel,
	topic_count: usize,
	fact_count: usize,
	in_view: Option<&InView>,
	can_open_chains: bool,
	pad_x: gpui_kit::Pixels,
	cx: &App,
) -> AnyElement {
	let tokens = &cx.look().tokens;
	let has_facts = fact_count > 0;
	let whole_key = || {
		let page = model.page.clone();
		Key::new(ctl(PAGE, "whole-space"), KeyKind::Flat)
			.h(tokens.size.bar_key)
			.px(px(10.))
			.child(Words::new("Whole space", Role::Ui, tokens.text.two).named(PAGE, "whole-space-label"))
			.on_click(move |_, _, cx| page.update(cx, |g, cx| g.fly_whole(cx)))
	};

	let mut bar = h_flex().id(reg("graph:foot")).w_full().max_w(tokens.size.page_max_w).mx_auto().flex_none().h(px(48.)).px(pad_x).items_center().gap(px(20.)).test_support();

	if let Some(matches) = &model.matches {
		bar = bar.child(find_status(matches, topic_count, cx));
	} else if has_facts && let Some(iv) = in_view && topic_count > 0 {
		bar = bar.child(in_view_counts(iv, cx)).child(whole_key());
	} else if has_facts {
		if topic_count > 0 {
			bar = bar.child(count_pair(topic_count, "topic", "topics-count", cx));
		}
		if can_open_chains {
			let open_page = model.page.clone();
			let facts_key = Key::new(ctl(PAGE, "all-facts"), KeyKind::Flat)
				.h(tokens.size.bar_key)
				.px(px(8.))
				.tip("View all facts")
				.child(count_pair(fact_count, "fact", "facts-count", cx))
				.on_click(move |_, window, cx| open_page.update(cx, |g, cx| g.open_chains(window, cx)));
			bar = bar.child(facts_key);
		} else {
			bar = bar.child(count_pair(fact_count, "fact", "facts-count", cx));
		}
		if in_view.is_some() {
			bar = bar.child(whole_key());
		}
	}

	bar.into_any_element()
}

fn find_status(matches: &FindMatches, topic_count: usize, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	if matches.topics.is_empty() && matches.facts.is_empty() {
		return Words::new("Nothing matches", Role::Ui, tokens.text.two).named(PAGE, "no-match").into_any_element();
	}
	let mut row = h_flex().items_center().gap(px(14.));
	if topic_count > 0 {
		row = row.child(count_pair(matches.topics.len(), "topic", "match-topics", cx));
	}
	row.child(count_pair(matches.facts.len(), "fact", "match-facts", cx)).into_any_element()
}

fn in_view_counts(iv: &InView, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	if let Some(name) = &iv.name {
		h_flex()
			.items_center()
			.gap(px(14.))
			.child(Words::new(name.clone(), Role::Ui, tokens.text.one).named(PAGE, "in-view-topic"))
			.child(
				h_flex()
					.items_center()
					.gap(px(5.))
					.child(Words::new(format!("{}", iv.lit), Role::Count, tokens.text.one).named(PAGE, "in-view-lit"))
					.child(Words::new("of", Role::Ui, tokens.text.two).named(PAGE, "in-view-of"))
					.child(Words::new(format!("{}", iv.facts), Role::Count, tokens.text.one).named(PAGE, "in-view-total"))
					.child(Words::new("lit", Role::Ui, tokens.text.two).named(PAGE, "in-view-lit-word")),
			)
			.into_any_element()
	} else {
		h_flex()
			.items_center()
			.gap(px(14.))
			.child(count_pair(iv.topics, "topic", "in-view-topics", cx))
			.child(count_pair(iv.facts, "fact", "in-view-facts", cx))
			.into_any_element()
	}
}

fn count_pair(n: usize, singular: &str, name: &str, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let word = if n == 1 { singular.to_owned() } else { format!("{singular}s") };
	h_flex()
		.items_baseline()
		.gap(px(8.))
		.child(Words::new(format!("{n}"), Role::Count, tokens.text.one).named(PAGE, &format!("{name}-n")))
		.child(Words::new(word, Role::Ui, tokens.text.two).named(PAGE, &format!("{name}-w")))
		.into_any_element()
}
