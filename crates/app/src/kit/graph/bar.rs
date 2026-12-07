//! Graph page's failed-import lines and pinned foot line (topic & fact counts, All-facts trigger,
//! Find match status, in-view counts + Whole space, Reset layout, and zoom controls).

use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, TestSupportExt as _, px};

use super::PAGE;
use crate::derive::graph::{Cam, FindMatches, InView, zoomed};
use crate::kit::keys::{Key, KeyKind};
use crate::kit::words::{Role, Words};
use crate::kit::zoom_strip::{ZoomStrip, zoom_strip};
use crate::kit::{ctl, reg};
use crate::look::ActiveLook as _;
use crate::pages::graph::GraphModel;

/// Counts, view state, and live zoom bounds rendered in the Graph page's pinned foot bar.
pub(crate) struct FootInfo<'a> {
	pub(crate) topic_count: usize,
	pub(crate) fact_count: usize,
	pub(crate) in_view: Option<&'a InView>,
	pub(crate) can_open_chains: bool,
	pub(crate) zoom: Option<(Cam, f32)>,
}

/// The lines saying which added files failed, over the graph; Find and No space's Add files are
/// words in the top bar.
pub(crate) fn import_errors(model: &GraphModel, pad_x: gpui_kit::Pixels, cx: &App) -> Option<AnyElement> {
	if model.import_errors.is_empty() {
		return None;
	}
	let tokens = &cx.look().tokens;
	let errs = model
		.import_errors
		.iter()
		.enumerate()
		.map(|(i, err)| Words::new(err.clone(), Role::Ui, tokens.status.wrong).named(PAGE, &format!("import-err-{i}")).wraps());
	Some(v_flex().id(reg("graph:import-errors")).w_full().max_w(tokens.size.page_max_w).mx_auto().px(pad_x).pt(px(12.)).gap(px(2.)).children(errs).test_support().into_any_element())
}

/// Pinned foot line at the bottom of the Graph page (topic/fact counts, All facts, Whole space,
/// Reset layout, and right-aligned zoom controls).
pub(crate) fn foot_bar(model: &GraphModel, info: FootInfo<'_>, pad_x: gpui_kit::Pixels, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let has_facts = info.fact_count > 0;
	let whole_key = || {
		let page = model.page.clone();
		Key::new(ctl(PAGE, "whole-space"), KeyKind::Plain)
			.h(tokens.size.bar_key)
			.px(px(12.))
			.child(Words::new("Whole space", Role::Key, tokens.text.one).named(PAGE, "whole-space-label"))
			.on_click(move |_, _, cx| page.update(cx, |g, cx| g.fly_whole(cx)))
	};

	let all_facts_plate = || {
		let open_page = model.page.clone();
		Key::new(ctl(PAGE, "all-facts"), KeyKind::Plain)
			.h(tokens.size.bar_key)
			.px(px(12.))
			.tip("View all facts")
			.child(Words::new("All facts", Role::Key, tokens.text.one).named(PAGE, "all-facts-label"))
			.on_click(move |_, window, cx| open_page.update(cx, |g, cx| g.open_chains(window, cx)))
	};

	let mut left = h_flex().flex_wrap().items_center().gap_x(px(12.)).gap_y(px(6.));

	if let Some(matches) = &model.matches {
		left = left.child(find_status(matches, info.topic_count, cx));
	} else if has_facts && let Some(iv) = info.in_view && info.topic_count > 0 {
		left = left.child(in_view_counts(iv, cx)).child(whole_key());
		if info.can_open_chains {
			left = left.child(all_facts_plate());
		}
	} else if has_facts {
		if info.topic_count > 0 {
			left = left.child(count_pair(info.topic_count, "topic", "topics-count", cx));
		}
		left = left.child(count_pair(info.fact_count, "fact", "facts-count", cx));
		if info.can_open_chains {
			left = left.child(all_facts_plate());
		}
		if info.in_view.is_some() {
			left = left.child(whole_key());
		}
	}

	if has_facts && model.matches.is_none() && model.has_custom_layout {
		let reset_page = model.page.clone();
		let reset_key = Key::new(ctl(PAGE, "reset-layout"), KeyKind::Plain)
			.h(tokens.size.bar_key)
			.px(px(12.))
			.child(Words::new("Reset layout", Role::Key, tokens.text.one).named(PAGE, "reset-layout-label"))
			.on_click(move |_, _, cx| reset_page.update(cx, |g, cx| g.reset_layout(cx)));
		left = left.child(reset_key);
	}

	let zoom_controls = info.zoom.filter(|_| has_facts).map(|(cam, max_zoom)| zoom_group(model, cam, max_zoom, cx));

	h_flex()
		.id(reg("graph:foot"))
		.w_full()
		.max_w(tokens.size.page_max_w)
		.mx_auto()
		.flex_none()
		.min_h(px(48.))
		.py(px(6.))
		.px(pad_x)
		.flex_wrap()
		.items_center()
		.justify_between()
		.gap_x(px(16.))
		.gap_y(px(4.))
		.child(left)
		.children(zoom_controls)
		.test_support()
		.into_any_element()
}

fn zoom_group(model: &GraphModel, cam: Cam, max_zoom: f32, cx: &App) -> AnyElement {
	let at_min = !zoomed(cam);
	let at_max = cam.z >= max_zoom.max(1.) - 0.01;
	let (out_page, reset_page, in_page) = (model.page.clone(), model.page.clone(), model.page.clone());
	zoom_strip(
		ZoomStrip {
			page: PAGE,
			zoom: cam.z,
			disable_out: at_min,
			disable_reset: at_min,
			disable_in: at_max,
			on_out: Box::new(move |_, _, cx| out_page.update(cx, |g, cx| g.zoom_out(cx))),
			on_reset: Box::new(move |_, _, cx| reset_page.update(cx, |g, cx| g.fly_whole(cx))),
			on_in: Box::new(move |_, _, cx| in_page.update(cx, |g, cx| g.zoom_in(cx))),
		},
		cx,
	)
	.flex_none()
	.ml_auto()
	.into_any_element()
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
			.flex_wrap()
			.items_center()
			.gap_x(px(14.))
			.gap_y(px(4.))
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
