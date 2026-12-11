//! Graph page's failed-import lines and pinned foot (topic and fact counts, All facts, All spaces,
//! Find match status, in-view counts and Whole space, Reset layout, and the zoom capsule). The foot's
//! lines depend on its width alone (`derive/graph_foot.rs`).

use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Div, ElementId, Hsla, Pixels, SharedString, TestSupportExt as _, Window, div, px};

use super::PAGE;
use crate::derive::all_facts::TickMark;
use crate::derive::graph::{Cam, InView, zoomed};
use crate::derive::graph_foot::{FootLines, PART_GAP, foot_lines, foot_xs};
use crate::kit::keys::{Key, KeyKind};
use crate::kit::marks::on_off;
use crate::kit::words::{Role, Words, width_of};
use crate::kit::zoom_strip::{ZoomStrip, zoom_strip};
use crate::kit::{ctl, reg};
use crate::look::ActiveLook as _;
use crate::motion::{self, Travel};
use crate::pages::graph::GraphModel;

/// The foot's room over its first line and under its last, above the window's edge, and between lines.
const FOOT_TOP: f32 = 8.;
const FOOT_BOTTOM: f32 = 24.;
const LINE_GAP: f32 = 4.;
/// The widest a topic's name gets in the counts; a longer one is cut with "…".
const NAME_CAP: f32 = 200.;
/// The counts at their widest, so the lines never change with them.
const MOST_COUNTED: &str = "9999";

/// Counts, view state, and live zoom bounds rendered in the Graph page's pinned foot bar.
pub(crate) struct FootInfo<'a> {
	pub(crate) topic_count: usize,
	pub(crate) fact_count: usize,
	pub(crate) in_view: Option<&'a InView>,
	pub(crate) can_list_facts: bool,
	pub(crate) zoom: Option<(Cam, f32)>,
}

/// The lines saying what failed over the graph: added files, and spaces All spaces could not read.
pub(crate) fn error_lines(model: &GraphModel, pad_x: gpui_kit::Pixels, cx: &App) -> Option<AnyElement> {
	if model.errors.is_empty() {
		return None;
	}
	let tokens = &cx.look().tokens;
	let errs = model.errors.iter().enumerate().map(|(i, err)| Words::new(err.clone(), Role::Ui, tokens.status.wrong).named(PAGE, &format!("error-{i}")).wraps());
	Some(v_flex().id(reg("graph:errors")).w_full().max_w(tokens.size.page_max_w).mx_auto().px(pad_x).pt(px(12.)).gap(px(2.)).children(errs).test_support().into_any_element())
}

/// The foot's parts in their order on its lines; the zoom keys follow at the right.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Part {
	Counts,
	AllFacts,
	AllSpaces,
	Reset,
	Whole,
}

const PARTS: [Part; 5] = [Part::Counts, Part::AllFacts, Part::AllSpaces, Part::Reset, Part::Whole];

impl Part {
	/// The key's words; the counts have none.
	fn label(self) -> &'static str {
		match self {
			Part::Counts => "",
			Part::AllFacts => "All facts",
			Part::AllSpaces => "All spaces",
			Part::Reset => "Reset layout",
			Part::Whole => "Whole space",
		}
	}

	/// How wide the part is drawn, the counts saying `counts`.
	fn width(self, counts: &[Run], window: &Window, cx: &App) -> f32 {
		match self {
			Part::Counts => runs_width(counts, window, cx),
			// All spaces has its on/off mark and a gap before its words.
			Part::AllSpaces => 16. + 16. + 8. + text_width(self.label(), Role::Key, window, cx) + 16.,
			_ => 16. + text_width(self.label(), Role::Key, window, cx) + 16.,
		}
	}
}

/// The foot at one width: the line of each part, from the widest each part gets.
pub(crate) struct FootLayout {
	lines: FootLines,
}

impl FootLayout {
	/// The foot for a page `room_w` wide with `pad_x` at each side.
	pub(crate) fn of(room_w: f32, pad_x: Pixels, window: &Window, cx: &App) -> FootLayout {
		let widest = PARTS.map(|part| if part == Part::Counts { widest_counts(window, cx) } else { part.width(&[], window, cx) });
		let tokens = &cx.look().tokens;
		let zoom = 2. * f32::from(tokens.size.key) + (16. + text_width("9999%", Role::Count, window, cx)).max(60.);
		FootLayout { lines: foot_lines(&widest, zoom, room_w - 2. * f32::from(pad_x)) }
	}

	/// The foot's height, the same whatever its parts show.
	pub(crate) fn height(&self, cx: &App) -> f32 {
		let lines = self.lines.count() as f32;
		FOOT_TOP + lines * f32::from(cx.look().tokens.size.key) + (lines - 1.) * LINE_GAP + FOOT_BOTTOM
	}
}

/// Pinned foot at the bottom of the Graph page: the counts, All facts, All spaces, Reset layout
/// and Whole space on the lines `layout` gives them, and the zoom keys at the right of the last.
/// A part whose place changes glides there.
pub(crate) fn foot_bar(model: &GraphModel, info: FootInfo<'_>, layout: &FootLayout, pad_x: Pixels, window: &mut Window, cx: &mut App) -> AnyElement {
	let has_facts = info.fact_count > 0;
	let keys = has_facts && model.matches.is_none();
	let counts = counts_runs(model, &info, cx);
	let shown = PARTS.map(|part| match part {
		Part::Counts => !counts.is_empty(),
		Part::AllFacts => keys && info.can_list_facts,
		Part::AllSpaces => keys,
		Part::Reset => keys && model.has_custom_layout,
		Part::Whole => keys && info.in_view.is_some(),
	});
	let widths: Vec<Option<f32>> = PARTS.iter().zip(shown).map(|(part, shown)| shown.then(|| part.width(&counts, window, cx))).collect();
	let xs = foot_xs(&layout.lines.parts, &widths);
	let line_h = f32::from(cx.look().tokens.size.key) + LINE_GAP;
	let mut rows: Vec<Vec<AnyElement>> = (0..layout.lines.count()).map(|_| Vec::new()).collect();
	let mut counts = Some(counts);
	for (at, part) in PARTS.iter().enumerate() {
		let Some(width) = widths[at] else { continue };
		let line = layout.lines.parts[at];
		let el = match part {
			Part::Counts => runs_element(counts.take().unwrap_or_default()),
			Part::AllFacts => all_facts_key(model, cx),
			Part::AllSpaces => all_spaces_key(model, cx),
			Part::Reset => reset_key(model, cx),
			Part::Whole => whole_key(model, cx),
		};
		// Each part takes the width the lines were worked out with, so it is drawn where they say.
		rows[line].push(travelling(&format!("{part:?}"), (xs[at], line as f32 * line_h), el, window, cx).w(px(width)).into_any_element());
	}
	if let Some((cam, max_zoom)) = info.zoom.filter(|_| has_facts) {
		// At the right of its line, so only its line changes.
		let line = layout.lines.zoom;
		rows[line].push(travelling("zoom", (0., line as f32 * line_h), zoom_group(model, cam, max_zoom, cx), window, cx).ml_auto().into_any_element());
	}
	let key_h = cx.look().tokens.size.key;
	let lines = rows.into_iter().map(|row| h_flex().w_full().h(key_h).items_center().gap_x(px(PART_GAP)).children(row));
	// The height eases with the same move as the parts, so a key travelling to a new last line
	// stays the same height above the window's edge all the way.
	let mv = cx.look().moves.glide;
	let height = window.with_element_namespace(ElementId::Name("graph:foot".into()), |window| motion::to("height", layout.height(cx), mv, Travel::Place, window, cx));
	div()
		.id(reg("graph:foot"))
		.w_full()
		.flex_none()
		.h(px(height))
		.overflow_hidden()
		.child(v_flex().w_full().flex_none().pt(px(FOOT_TOP)).pb(px(FOOT_BOTTOM)).px(pad_x).gap(px(LINE_GAP)).children(lines))
		.test_support()
		.into_any_element()
}

/// `el` drawn where its row puts it, `at` being that place worked out ahead: when `at` changes,
/// it starts where it was and glides to its new place.
fn travelling(name: &str, at: (f32, f32), el: AnyElement, window: &mut Window, cx: &mut App) -> Div {
	let mv = cx.look().moves.glide;
	let (x, y) = window.with_element_namespace(ElementId::Name(format!("graph:foot:{name}").into()), |window| {
		(motion::to("x", at.0, mv, Travel::Place, window, cx), motion::to("y", at.1, mv, Travel::Place, window, cx))
	});
	div().flex_none().relative().left(px(x - at.0)).top(px(y - at.1)).child(el)
}

fn text_width(text: &str, role: Role, window: &Window, cx: &App) -> f32 {
	f32::from(width_of(text, role, window, cx)).ceil() + 1.
}

fn whole_key(model: &GraphModel, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let page = model.page.clone();
	Key::new(ctl(PAGE, "whole-space"), KeyKind::Tile)
		.w_full()
		.h(tokens.size.key)
		.px(px(16.))
		.child(Words::new(Part::Whole.label(), Role::Key, tokens.text.one).named(PAGE, "whole-space-label"))
		.on_click(move |_, _, cx| page.update(cx, |g, cx| g.fly_whole(cx)))
		.into_any_element()
}

fn all_facts_key(model: &GraphModel, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let open_page = model.page.clone();
	Key::new(ctl(PAGE, "all-facts"), KeyKind::Tile)
		.w_full()
		.h(tokens.size.key)
		.px(px(16.))
		.tip("View all facts")
		.child(Words::new(Part::AllFacts.label(), Role::Key, tokens.text.one).named(PAGE, "all-facts-label"))
		.on_click(move |_, window, cx| open_page.update(cx, |g, cx| g.open_all_facts(window, cx)))
		.into_any_element()
}

/// On, it shows every open space and Unsorted with the open one; it is not kept past the Graph.
fn all_spaces_key(model: &GraphModel, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let (page, on) = (model.page.clone(), model.all_spaces);
	Key::new(ctl(PAGE, "all-spaces"), KeyKind::Tile)
		.w_full()
		.h(tokens.size.key)
		.px(px(16.))
		.gap(px(8.))
		.child(on_off(if on { TickMark::Checked } else { TickMark::Empty }, cx))
		.child(Words::new(Part::AllSpaces.label(), Role::Key, tokens.text.one).named(PAGE, "all-spaces-label"))
		.on_click(move |_, _, cx| page.update(cx, |g, cx| g.set_all_spaces(!on, cx)))
		.into_any_element()
}

fn reset_key(model: &GraphModel, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let reset_page = model.page.clone();
	Key::new(ctl(PAGE, "reset-layout"), KeyKind::Tile)
		.w_full()
		.h(tokens.size.key)
		.px(px(16.))
		.child(Words::new(Part::Reset.label(), Role::Key, tokens.text.one).named(PAGE, "reset-layout-label"))
		.on_click(move |_, _, cx| reset_page.update(cx, |g, cx| g.reset_layout(cx)))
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
	.into_any_element()
}

/// A run of words in the counts and the room before it; the topic's name is cut at `NAME_CAP`.
struct Run {
	words: SharedString,
	role: Role,
	ink: Hsla,
	name: String,
	before: f32,
	capped: bool,
}

impl Run {
	fn new(words: impl Into<SharedString>, role: Role, ink: Hsla, name: &str, before: f32) -> Run {
		Run { words: words.into(), role, ink, name: name.to_owned(), before, capped: false }
	}
}

/// What the counts say now: what Find matches, what is in view, or the whole graph's counts.
fn counts_runs(model: &GraphModel, info: &FootInfo<'_>, cx: &App) -> Vec<Run> {
	let tokens = &cx.look().tokens;
	let topics = info.topic_count > 0;
	if let Some(matches) = &model.matches {
		if matches.topics.is_empty() && matches.facts.is_empty() {
			return vec![Run::new("Nothing matches", Role::Ui, tokens.text.two, "no-match", 0.)];
		}
		let mut runs = if topics { count_pair(matches.topics.len(), "topic", "match-topics", 0., cx) } else { Vec::new() };
		runs.extend(count_pair(matches.facts.len(), "fact", "match-facts", if topics { 14. } else { 0. }, cx));
		return runs;
	}
	if info.fact_count == 0 {
		return Vec::new();
	}
	match info.in_view.filter(|_| topics) {
		Some(InView { name: Some(name), lit, facts, .. }) => vec![
			Run { capped: true, ..Run::new(name.clone(), Role::Ui, tokens.text.one, "in-view-topic", 0.) },
			Run::new(format!("{lit}"), Role::Count, tokens.text.one, "in-view-lit", 14.),
			Run::new("of", Role::Ui, tokens.text.two, "in-view-of", 5.),
			Run::new(format!("{facts}"), Role::Count, tokens.text.one, "in-view-total", 5.),
			Run::new("lit", Role::Ui, tokens.text.two, "in-view-lit-word", 5.),
		],
		Some(iv) => {
			let mut runs = count_pair(iv.topics, "topic", "in-view-topics", 0., cx);
			runs.extend(count_pair(iv.facts, "fact", "in-view-facts", 14., cx));
			runs
		}
		None => {
			let mut runs = if topics { count_pair(info.topic_count, "topic", "topics-count", 0., cx) } else { Vec::new() };
			runs.extend(count_pair(info.fact_count, "fact", "facts-count", if topics { 14. } else { 0. }, cx));
			runs
		}
	}
}

fn count_pair(n: usize, singular: &str, name: &str, before: f32, cx: &App) -> Vec<Run> {
	let tokens = &cx.look().tokens;
	let word = if n == 1 { singular.to_owned() } else { format!("{singular}s") };
	vec![Run::new(format!("{n}"), Role::Count, tokens.text.one, &format!("{name}-n"), before), Run::new(word, Role::Ui, tokens.text.two, &format!("{name}-w"), 8.)]
}

/// How wide `runs` are drawn.
fn runs_width(runs: &[Run], window: &Window, cx: &App) -> f32 {
	runs.iter().map(|run| run.before + if run.capped { text_width(&run.words, run.role, window, cx).min(NAME_CAP) } else { text_width(&run.words, run.role, window, cx) }).sum()
}

/// The counts at their widest: a topic's name at its cap with its lit count, or the whole graph's
/// counts, at the most each counts.
fn widest_counts(window: &Window, cx: &App) -> f32 {
	let n = text_width(MOST_COUNTED, Role::Count, window, cx);
	let ui = |text: &str| text_width(text, Role::Ui, window, cx);
	let in_view = NAME_CAP + 14. + n + 5. + ui("of") + 5. + n + 5. + ui("lit");
	let whole = n + 8. + ui("topics") + 14. + n + 8. + ui("facts");
	in_view.max(whole)
}

fn runs_element(runs: Vec<Run>) -> AnyElement {
	h_flex()
		.flex_none()
		.items_center()
		.children(runs.into_iter().map(|run| {
			let words = Words::new(run.words, run.role, run.ink).named(PAGE, &run.name);
			let part = if run.capped { div().min_w_0().max_w(px(NAME_CAP)).child(words.cut()) } else { div().flex_none().child(words) };
			part.ml(px(run.before))
		}))
		.into_any_element()
}
