//! Graph page's failed-import lines and pinned foot (topic and fact counts, All facts, Find,
//! All spaces, Reset layout, Whole space, and the zoom capsule). The foot's lines depend on its
//! width alone (`derive/graph_foot.rs`), and Find grows in place using the hidden keys' room.

use std::rc::Rc;

use gpui_kit::base::ElementExt as _;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, ElementId, Hsla, Pixels, Role as A11yRole, SharedString, TestSupportExt as _, Toggled, Window, div, px};

use super::PAGE;
use super::foot_slots::{FootPart, render_lines};
use crate::derive::all_facts::TickMark;
use crate::derive::graph::{Cam, InView, zoomed};
use crate::derive::graph_foot::{FIND_CLOSE_GAP, FIND_FIELD_MIN, FootLines, PART_GAP, find_field_width, foot_lines};
use crate::kit::changing::crossing;
use crate::kit::keys::{self, Key, KeyKind};
use crate::kit::marks::on_off;
use crate::kit::notice::keep_clear;
use crate::kit::words::{Role, Words, width_of};
use crate::kit::zoom_strip::{ZoomStrip, zoom_strip};
use crate::kit::{clipping, ctl, field, reg};
use crate::look::ActiveLook as _;
use crate::motion::way_back::{self, Way};
use crate::motion::{self, SlotDraw, Travel};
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
	pub(crate) matched_facts: usize,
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
	let errs = model.errors.iter().enumerate().map(|(i, err)| Words::new(err.clone(), Role::Ui, tokens.error_ink()).named(PAGE, &format!("error-{i}")).wraps());
	Some(v_flex().id(reg("graph:errors")).w_full().max_w(tokens.size.page_max_w).mx_auto().px(pad_x).pt(px(12.)).gap(px(2.)).children(errs).test_support().into_any_element())
}

/// The foot's parts in their order on its lines; the zoom keys follow at the right.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Part {
	Counts,
	AllFacts,
	Find,
	AllSpaces,
	Reset,
	Whole,
}

const PARTS: [Part; 6] = [Part::Counts, Part::AllFacts, Part::Find, Part::AllSpaces, Part::Reset, Part::Whole];
const FIND_INDEX: usize = 2;

impl Part {
	/// Stable slot key for motion state.
	fn key(self) -> &'static str {
		match self {
			Part::Counts => "Counts",
			Part::AllFacts => "AllFacts",
			Part::Find => "Find",
			Part::AllSpaces => "AllSpaces",
			Part::Reset => "Reset",
			Part::Whole => "Whole",
		}
	}

	/// The key's words; the counts have none.
	fn label(self) -> &'static str {
		match self {
			Part::Counts => "",
			Part::AllFacts => "All facts",
			Part::Find => "Find",
			Part::AllSpaces => "All spaces",
			Part::Reset => "Reset layout",
			Part::Whole => "Whole space",
		}
	}

	/// How wide the part is drawn at rest, the counts saying `counts`.
	fn width(self, counts: &[Run], window: &Window, cx: &App) -> f32 {
		match self {
			Part::Counts => runs_width(counts, window, cx),
			// All spaces has its on/off mark and a gap before its words.
			Part::AllSpaces => 16. + 16. + 8. + text_width(self.label(), Role::Key, window, cx) + 16.,
			_ => 16. + text_width(self.label(), Role::Key, window, cx) + 16.,
		}
	}
}

/// The foot at one width: the line of each part, from the widest each part gets, and the open Find
/// field's width for this room.
#[derive(Clone)]
pub(crate) struct FootLayout {
	lines: FootLines,
	find_field_w: f32,
}

impl FootLayout {
	/// The foot for a page `room_w` wide with `pad_x` at each side.
	pub(crate) fn of(room_w: f32, pad_x: Pixels, window: &Window, cx: &App) -> FootLayout {
		let counts_widest = widest_counts(window, cx);
		let widest = PARTS.map(|part| if part == Part::Counts { counts_widest } else { part.width(&[], window, cx) });
		let tokens = &cx.look().tokens;
		let key_w = f32::from(tokens.size.key);
		let zoom = 2. * key_w + (16. + text_width("9999%", Role::Count, window, cx)).max(60.);
		let room = room_w - 2. * f32::from(pad_x);
		let min_find_open = FIND_FIELD_MIN + FIND_CLOSE_GAP + key_w;
		let lines = foot_lines(&widest, Some((FIND_INDEX, min_find_open)), zoom, room);
		let find_field_w = find_field_width(&lines, FIND_INDEX, counts_widest, zoom, key_w, room);
		FootLayout { lines, find_field_w }
	}

	/// The foot's height, the same whatever its parts show.
	pub(crate) fn height(&self, cx: &App) -> f32 {
		let lines = self.lines.count() as f32;
		FOOT_TOP + lines * f32::from(cx.look().tokens.size.key) + (lines - 1.) * LINE_GAP + FOOT_BOTTOM
	}
}

/// Pinned foot at the bottom of the Graph page: the counts, All facts, Find, All spaces, Reset
/// layout and Whole space on the lines `layout` gives them, and the zoom keys at the right of the
/// last. Opening Find hides the other action keys and grows the field into their room without
/// changing the foot's height.
pub(crate) fn foot_bar(model: &GraphModel, info: FootInfo<'_>, layout: &FootLayout, pad_x: Pixels, window: &mut Window, cx: &mut App) -> AnyElement {
	let action_keys = !model.find_open;
	let counts = counts_runs(model, &info, cx);
	let key_h = cx.look().tokens.size.key;
	let open_find_w = layout.find_field_w + FIND_CLOSE_GAP + f32::from(key_h);
	let line_h = f32::from(key_h) + LINE_GAP;
	let mut counts = Some(counts);
	let counts_w = counts.as_deref().map_or(0., |runs| runs_width(runs, window, cx));

	let parts: Vec<FootPart> = PARTS
		.iter()
		.enumerate()
		.map(|(at, &part)| {
			let line = layout.lines.parts[at];
			let (shown, width, grown, draw): (bool, f32, Option<bool>, SlotDraw) = match part {
				Part::Counts => {
					let runs = counts.take().unwrap_or_default();
					let shown = !runs.is_empty();
					let runs = Rc::new(runs);
					(shown, counts_w, None, Rc::new(move |_, window, cx| runs_element(&runs, window, cx)))
				}
				Part::AllFacts => {
					let m = model.clone();
					(action_keys && info.can_list_facts, part.width(&[], window, cx), None, Rc::new(move |_, _, cx| all_facts_key(&m, cx)))
				}
				Part::Find => {
					let m = model.clone();
					let closed_w = part.width(&[], window, cx);
					let field_w = layout.find_field_w;
					let w = if model.find_open { open_find_w } else { closed_w };
					let draw: SlotDraw = if model.find_open {
						Rc::new(move |way, window, cx| find_open_box(&m, (closed_w, field_w, open_find_w), way, window, cx))
					} else {
						Rc::new(move |_, _, cx| find_key(&m, cx))
					};
					(true, w, Some(model.find_open), draw)
				}
				Part::AllSpaces => {
					let m = model.clone();
					(action_keys, part.width(&[], window, cx), None, Rc::new(move |_, window, cx| all_spaces_key(&m, window, cx)))
				}
				Part::Reset => {
					let m = model.clone();
					(action_keys && model.has_custom_layout, part.width(&[], window, cx), None, Rc::new(move |_, _, cx| reset_key(&m, cx)))
				}
				Part::Whole => {
					let m = model.clone();
					(action_keys && info.in_view.is_some(), part.width(&[], window, cx), None, Rc::new(move |_, _, cx| whole_key(&m, cx)))
				}
			};
			FootPart { key: part.key(), line, width, shown, grown, draw }
		})
		.collect();

	let mut rows = render_lines(parts, layout.lines.count(), line_h, key_h, window, cx);
	let mv = cx.look().moves.glide;
	if let Some((cam, max_zoom)) = info.zoom {
		let line = layout.lines.zoom;
		let y_target = line as f32 * line_h;
		let y = window.with_element_namespace(ElementId::Name("graph:foot:zoom".into()), |window| motion::to("y", y_target, mv, Travel::Place, window, cx));
		rows[line].push(div().flex_none().relative().top(px(y - y_target)).ml_auto().child(zoom_group(model, cam, max_zoom, cx)).into_any_element());
	}
	let lines = rows.into_iter().map(|row| h_flex().w_full().h(key_h).items_center().gap_x(px(PART_GAP)).children(row));
	// The height eases with the same move as the parts, so a key travelling to a new last line
	// stays the same height above the window's edge all the way.
	let height = window.with_element_namespace(ElementId::Name("graph:foot".into()), |window| motion::to("height", layout.height(cx), mv, Travel::Place, window, cx));
	div()
		.id(reg("graph:foot"))
		.w_full()
		.flex_none()
		.h(px(height))
		.overflow_hidden()
		.on_prepaint(keep_clear)
		.child(v_flex().w_full().flex_none().pt(px(FOOT_TOP)).pb(px(FOOT_BOTTOM)).px(pad_x).gap(px(LINE_GAP)).children(lines))
		.test_support()
		.into_any_element()
}

fn text_width(text: &str, role: Role, window: &Window, cx: &App) -> f32 {
	f32::from(width_of(text, role, window, cx)).ceil() + 1.
}

fn find_key(model: &GraphModel, cx: &App) -> AnyElement {
	let tokens = &cx.look().tokens;
	let page = model.page.clone();
	Key::new(ctl(PAGE, "find"), KeyKind::Tile)
		.w_full()
		.h(tokens.size.key)
		.px(px(16.))
		.with_focus(model.find_key_focus.clone())
		.tip("Find a topic or fact")
		.child(Words::new(Part::Find.label(), Role::Key, tokens.text.one).named(PAGE, "find-label"))
		.on_click(move |_, window, cx| page.update(cx, |g, cx| g.toggle_find(window, cx)))
		.into_any_element()
}

/// Find open, drawn at `way`: its width on screen and, on its way back to its key, how much of the
/// open field is still kept, while its room travels or holds for its fade. Going back, the field and
/// the close key fade out where they stand before the room starts to shut.
fn find_open_box(model: &GraphModel, (closed_w, field_w, open_w): (f32, f32, f32), way: Option<Way>, window: &mut Window, cx: &mut App) -> AnyElement {
	let page = model.page.clone();
	let key_h = cx.look().tokens.size.key;
	let fade = way.and_then(|way| way.fade);
	let growing = way.filter(|way| fade.is_some() || way.width < open_w - 0.5).map(|way| way.width);
	let kept = way_back::tone("graph:find-kept", fade, 1., cx.look().moves.key, window, cx);
	let well_w = growing.map_or(field_w, |w| w.min(field_w).max(closed_w.min(w)));
	let tail_room = growing.map_or(open_w - field_w, |w| (w - well_w).max(0.));
	let find_op = growing.map_or(0., |_| (1. - (well_w - closed_w) / 28.).clamp(0., 1.));
	let input_start = (field_w - 26.).max(124.);
	let input_op = growing.map_or(1., |_| ((well_w - input_start) / (field_w - input_start).max(1.)).clamp(0., 1.)) * kept;
	let input = field::field_faded(PAGE, "find-field", "Find a topic or fact", &model.find_input, input_op, window, cx);
	let fading_label = (find_op > 0.01).then(|| {
		let ink = cx.look().tokens.text.one;
		div().absolute().inset_0().px(px(16.)).flex().items_center().opacity(find_op).child(Words::new(Part::Find.label(), Role::Key, ink))
	});
	let field_box = div().relative().flex_none().w(px(well_w)).child(input).children(fading_label);
	// Closing gives the keys to the Find key before that is drawn again, so this row holds them for it.
	let row = h_flex().flex_none().items_center().when(fade.is_some(), |row| row.track_focus(&model.find_key_focus)).child(field_box);
	if growing.is_some() && tail_room <= 0.5 {
		return row.into_any_element();
	}
	let close = keys::close(PAGE, "find-close", cx).tip("Close find").on_click(move |_, window, cx| page.update(cx, |g, cx| g.close_find(window, cx)));
	if growing.is_none() {
		let close = if kept < 1. { div().flex_none().opacity(kept).child(close).into_any_element() } else { close.into_any_element() };
		return row.gap(px(FIND_CLOSE_GAP)).child(close).into_any_element();
	}
	let close_w = f32::from(key_h);
	let close_op = ((tail_room - close_w * 0.72) / (close_w * 0.28).max(1.)).clamp(0., 1.) * kept;
	let tail_inner = h_flex().absolute().right_0().top_0().bottom_0().items_center().pl(px(FIND_CLOSE_GAP)).opacity(close_op).child(close);
	let tail = clipping(div(), "graph-find-tail").relative().flex_none().w(px(tail_room)).h(key_h).child(tail_inner).test_support();
	row.child(tail).into_any_element()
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
fn all_spaces_key(model: &GraphModel, window: &mut Window, cx: &mut App) -> AnyElement {
	let (page, on) = (model.page.clone(), model.all_spaces);
	let mark = on_off(ElementId::Name("on-off:all-spaces".into()), if on { TickMark::Checked } else { TickMark::Empty }, window, cx);
	let tokens = &cx.look().tokens;
	Key::new(ctl(PAGE, "all-spaces"), KeyKind::Tile)
		.role(A11yRole::CheckBox)
		.aria_toggled(if on { Toggled::True } else { Toggled::False })
		.w_full()
		.h(tokens.size.key)
		.px(px(16.))
		.gap(px(8.))
		.child(mark)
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
#[derive(Clone, PartialEq)]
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
	let real_facts = info.fact_count > 0;
	// Facts in no topic yet are counted alone, never after "0 topics".
	let pairs = |(n_topics, topics_name): (usize, &str), (n_facts, facts_name): (usize, &str)| {
		let with_topics = topics && (n_topics > 0 || n_facts == 0);
		let mut runs = if with_topics { count_pair(n_topics, "topic", topics_name, 0., cx) } else { Vec::new() };
		if real_facts {
			runs.extend(count_pair(n_facts, "fact", facts_name, if with_topics { 14. } else { 0. }, cx));
		}
		runs
	};
	if let Some(matches) = &model.matches {
		if matches.topics.is_empty() && info.matched_facts == 0 {
			return vec![Run::new("Nothing matches", Role::Ui, tokens.text.two, "no-match", 0.)];
		}
		// Ungrouped is lit with a fact of its own that matches, but it is no topic to count.
		let matched = model.data.ready().map_or(0, |data| data.topics.iter().filter(|t| !t.ungrouped && matches.topics.contains(t.id.as_ref())).count());
		return pairs((matched, "match-topics"), (info.matched_facts, "match-facts"));
	}
	match info.in_view.filter(|_| topics) {
		Some(InView { name: Some(name), lit, facts, .. }) => {
			let mut runs = vec![Run { capped: true, ..Run::new(name.clone(), Role::Ui, tokens.text.one, "in-view-topic", 0.) }];
			if *facts > 0 {
				runs.extend([
					Run::new(format!("{lit}"), Role::Count, tokens.text.one, "in-view-lit", 14.),
					Run::new("of", Role::Ui, tokens.text.two, "in-view-of", 5.),
					Run::new(format!("{facts}"), Role::Count, tokens.text.one, "in-view-total", 5.),
					Run::new("lit", Role::Ui, tokens.text.two, "in-view-lit-word", 5.),
				]);
			}
			runs
		}
		Some(iv) => pairs((iv.topics, "in-view-topics"), (iv.facts, "in-view-facts")),
		None => pairs((info.topic_count, "topics-count"), (info.fact_count, "facts-count")),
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

/// The counts' words, which change where they stand as the page's pick changes: the old travel up
/// and fade as the new come up to their place.
fn runs_element(runs: &Vec<Run>, window: &mut Window, cx: &mut App) -> AnyElement {
	let counts = crossing(
		PAGE,
		"counts",
		runs,
		|runs, named| {
			let line = h_flex().flex_none().items_center().children(runs.iter().map(|run| {
				let words = Words::new(run.words.clone(), run.role, run.ink);
				let part = if run.capped { div().min_w_0().max_w(px(NAME_CAP)).child(named.words(words.cut(), &run.name)) } else { div().flex_none().child(named.words(words, &run.name)) };
				part.ml(px(run.before))
			}));
			Some(line.into_any_element())
		},
		window,
		cx,
	);
	div().flex_none().child(counts).into_any_element()
}
