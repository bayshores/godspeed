//! Native GPUI Knowledge Graph kit: constellation canvas, top/foot bars, Topic & Fact panels,
//! All-facts chain table overlay, pixel moon renderer, and Delete fact confirmation dialog.

pub(crate) mod bar;
pub(crate) mod canvas;
mod canvas_paint;
pub(crate) mod chain_table;
mod panel_cache;
mod panel_links;
pub(crate) mod panels;
pub(crate) mod reveal;

use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Bounds, Entity, Hsla, Pixels, Point, Window, canvas, div, fill, point, px, size};
use gs_core::study::progress::{TopicStatus, ramp_step};

use crate::derive::graph::{MOON_N, MoonCellKind, moon_cells};
use crate::derive::graph_layout::StarTone;
use crate::kit::dialog::{self, AskFirst};
use crate::look::ActiveLook as _;
use crate::pages::graph::GraphPage;
use crate::records::graph::{GraphFactRecord, GraphTopicRecord};
use crate::records::space_study::Outcome;

/// Page prefix for every `ctl:` and `reg:` test id on the Graph page.
pub(crate) const PAGE: &str = "graph";

/// Quiet color for a topic's status square.
pub(crate) fn topic_hsla(status: TopicStatus, rate: Option<f64>, cx: &App) -> Hsla {
	let tokens = &cx.look().tokens;
	if status == TopicStatus::Untested {
		tokens.text.three
	} else {
		ramp_step(rate).map_or(tokens.text.three, |step| tokens.status.ramp[step.min(4)])
	}
}

/// Quiet color for a star in the far constellation view.
pub(crate) fn star_hsla(tone: StarTone, cx: &App) -> Hsla {
	let tokens = &cx.look().tokens;
	match tone {
		StarTone::Ramp(step) => tokens.status.ramp[step.min(4)],
		StarTone::Studied => tokens.text.three,
		StarTone::NotStudied => tokens.text.four.opacity(0.8),
	}
}

/// Quiet color for a fact's latest answer outcome in a pixel moon.
fn outcome_hsla(outcome: Outcome, cx: &App) -> Hsla {
	let tokens = &cx.look().tokens;
	match outcome {
		Outcome::Right => tokens.text.one,
		Outcome::Hinted => tokens.status.ramp[2],
		Outcome::Wrong => tokens.status.ramp[0],
		Outcome::DontKnow => tokens.text.three,
	}
}

/// Paints a 9x9 pixel moon for `fact` centered at `center` with total width/height `diameter`,
/// clipping rows top-to-bottom by `reveal_share` (`0..=1`, 9 hard steps for `.lh-print`).
pub(crate) fn paint_moon_revealed(fact: &GraphFactRecord, center: Point<Pixels>, diameter: f32, alpha: f32, reveal_share: f32, window: &mut Window, cx: &App) {
	let tokens = &cx.look().tokens;
	let cell = (diameter / MOON_N as f32).max(1.);
	let left = f32::from(center.x) - (cell * MOON_N as f32) / 2.;
	let top = f32::from(center.y) - (cell * MOON_N as f32) / 2.;
	let max_rows = ((MOON_N as f32) * reveal_share.clamp(0., 1.)).round() as usize;
	let asked = fact.latest.is_some();
	let lit_color = fact.latest.map_or(tokens.text.three, |o| outcome_hsla(o, cx));
	let rim_color = if !asked {
		if fact.in_lessons { tokens.text.three } else { tokens.text.four.opacity(0.75) }
	} else if fact.moon_phase == 0 {
		lit_color
	} else {
		tokens.text.three.opacity(0.65)
	};
	let dark_color = tokens.text.four.opacity(0.28);

	for (i, j, kind) in moon_cells(asked, fact.in_lessons, fact.moon_phase) {
		if j >= max_rows {
			continue;
		}
		let tone = match kind {
			MoonCellKind::Lit => lit_color,
			MoonCellKind::Rim | MoonCellKind::Center => rim_color,
			MoonCellKind::Dark => dark_color,
		};
		let rect = Bounds::new(point(px((left + i as f32 * cell).round()), px((top + j as f32 * cell).round())), size(px(cell.ceil()), px(cell.ceil())));
		window.paint_quad(fill(rect, tone.opacity(tone.a * alpha)));
	}
}

/// Paints a 9x9 pixel moon for `fact` centered at `center` with total width/height `diameter`.
pub(crate) fn paint_moon(fact: &GraphFactRecord, center: Point<Pixels>, diameter: f32, alpha: f32, window: &mut Window, cx: &App) {
	paint_moon_revealed(fact, center, diameter, alpha, 1.0, window, cx);
}

/// Renders a standalone pixel moon element of `diameter` points with top-to-bottom row reveal.
pub(crate) fn moon_element_revealed(fact: &GraphFactRecord, diameter: f32, reveal_share: f32) -> AnyElement {
	let fact = fact.clone();
	div()
		.flex_none()
		.size(px(diameter))
		.child(
			canvas(
				|_, _, _| {},
				move |bounds, (), window, cx| {
					let center = point(bounds.origin.x + bounds.size.width / 2., bounds.origin.y + bounds.size.height / 2.);
					paint_moon_revealed(&fact, center, diameter, 1.0, reveal_share, window, cx);
				},
			)
			.size_full(),
		)
		.into_any_element()
}

/// Renders a standalone pixel moon element of `diameter` points (used in TopicMoons, FactPane, and chips).
pub(crate) fn moon_element(fact: &GraphFactRecord, diameter: f32) -> AnyElement {
	moon_element_revealed(fact, diameter, 1.0)
}

/// Small colored topic status square used in topic link chips and tabs.
pub(crate) fn topic_mark(topic: &GraphTopicRecord, cx: &App) -> AnyElement {
	div().flex_none().size(px(8.)).rounded(cx.look().tokens.radius.square).bg(topic_hsla(topic.status, topic.rate, cx)).into_any_element()
}

/// Renders the Graph page's `"Delete fact?"` / `"Delete N facts?"` modal when open.
pub(crate) fn graph_dialog(page: &Entity<GraphPage>, window: &mut Window, cx: &mut App) -> Option<AnyElement> {
	page.update(cx, |g, cx| g.sweep_delete_modal(window, cx));
	let (title, body, busy, error) = {
		let g = page.read(cx);
		let modal = g.delete_modal.as_ref()?;
		let n = modal.nodes.len();
		let title: gpui_kit::SharedString = if n == 1 { "Delete fact?".into() } else { format!("Delete {n} facts?").into() };
		let preview: String = if n == 1 {
			modal.nodes[0].1.clone()
		} else {
			let shown: Vec<&str> = modal.nodes.iter().take(6).map(|(_, name)| name.as_str()).collect();
			if n > 6 { format!("{}, and {} more", shown.join(", "), n - 6) } else { shown.join(", ") }
		};
		let permanent = if n == 1 {
			"This permanently deletes the fact and every link that names it. This cannot be undone.".to_owned()
		} else {
			format!("This permanently deletes all {n} facts and every link that names them. This cannot be undone.")
		};
		(title, gpui_kit::SharedString::from(format!("{preview}\n\n{permanent}")), modal.busy, modal.error.clone())
	};
	let open = page.update(cx, |g, _| g.delete_modal.as_mut().and_then(|m| m.open.take()))?;
	let cancel_page = page.clone();
	let confirm_page = page.clone();
	let rendered = dialog::ask_first(
		&open,
		AskFirst { name: "graph-delete", title, body, action: "Delete".into(), danger: true, busy, error },
		move |window, cx| cancel_page.update(cx, |g, cx| g.cancel_delete(window, cx)),
		move |window, cx| confirm_page.update(cx, |g, cx| g.confirm_delete(window, cx)),
		window,
		cx,
	);
	page.update(cx, |g, _| {
		if let Some(modal) = &mut g.delete_modal {
			modal.open = Some(open);
		}
	});
	Some(rendered)
}
