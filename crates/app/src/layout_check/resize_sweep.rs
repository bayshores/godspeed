//! A drag of the window's edge, ten points a frame from 640 to 2200 and back, over each page that
//! took Home's place: the "+" page with no space, with closed spaces to reopen and with chats in no
//! space; the Unsorted chats list; a read-only chat with its foot beside eight open spaces; a
//! space's page beside seven others; and a space's page beside four others under real class names.
//! A space's sidebar is closed: it slides in and out where the window crosses the width it fits
//! at, which `screens_sidebar.rs` checks.
//! On every frame nothing is outside the window, covered, cut off
//! or a hollow box. No part changes place in one frame: a part may follow the window's edge, a point
//! for a point, and any move beyond that travels over frames, none carrying more than half of it,
//! each edge one way. A part that arrives on its way may, on its first frame, move with the parts of
//! its area already drawn, never more; after that it is held to the same rule. No part blinks out
//! for a frame or two. Getting wider, a wider window never shows fewer tabs or tags, nor any tab's
//! name shorter; getting narrower, the bar may show more where it takes two lines. Each way, the bar changes between one line and
//! two at most once (`derive::bar_lines::two_lines`). At both ends, at rest, the page keeps every
//! layout rule and asks for no frame.

use std::collections::HashMap;

use gpui_kit::test::{ElementSnapshot, TestQueryExt as _, TestWindowExt as _};
use gpui_kit::{AnyWindowHandle, Bounds, ElementId, HeadlessAppContext, Pixels, px, size};
use gs_base::clock;
use gs_base::time::{HOUR_MS, iso};
use gs_json::json;

use super::lesson_fixture::{self, CHAT_ID};
use super::lesson_views::load_arrival;
use super::motion::drawn_breaches;
use super::reach::click_in_sight;
use super::rules::{self, Found};
use super::screens_ask::{sample_models, unhealthy_setup};
use super::screens_tab_names::{first_space, long_named};
use super::screens_tab_row::{resize_now, with_spaces};
use super::space_page_motion::next_frame;
use super::{HEIGHT, check_frame_rules, frames_asked_at_rest, open, open_whole_in, settle, views};
use crate::derive::search::LessonSummary;
use crate::kit::{ctl, reg};
use crate::look::ActiveLook as _;
use crate::look::compose::Width;
use crate::pages::{Place, SpacePage};
use crate::pages::ask::AskFixture;
use crate::records::Read;
use crate::records::feed::Snapshot;
use crate::records::lesson::LessonRecord;
use crate::records::spaces::Space;

/// What the window's edge moves between two frames: a hand drags it this far or less.
const STEP: f32 = 10.;
const NARROWEST: f32 = 640.;
const WIDEST: f32 = 2200.;
/// The most of one move beyond the window's edge that a single frame may carry.
const SHARE: f32 = 0.5;
/// A move this small is a nudge of a point or two, not a change of place.
const NUDGE: f32 = 12.;
/// How many breaches a failing drag lists, so one fault seen on many frames stays readable.
const LISTED: usize = 24;
/// A frame's move of an edge, in points, that says which way it goes: less is the rounding of a
/// layout to whole points. Across, it counts beyond the step the window's edge took.
const WAY: f32 = 0.5;
/// Open spaces enough that the bar folds some of their tabs at every width of the drag.
const OPEN_SPACES: usize = 8;

/// Chats from before every chat had a space, as a learner's year leaves them: long and alike.
const TOPICS: [&str; 10] = [
	"Why the derivative of e to the x is e to the x, and what that says about growth",
	"Setting up the integral for a solid of revolution around the y axis",
	"Conditional probability with two dice when one of them is known to be even",
	"How a hash table resizes and why the amortized cost of an insert stays constant",
	"Preterite or imperfect: telling a story about last summer in Spanish",
	"Eigenvectors of a rotation matrix and why some of them are complex",
	"Reading the 1857 rebellion through letters written by soldiers on both sides",
	"Balancing redox reactions in basic solution, step by step with half reactions",
	"Pointers to pointers in C and what a segmentation fault is telling you",
	"Supply shocks, price ceilings and the shortage that follows them",
];
const TRIES: [&str; 4] = ["", ", second try", " before the midterm", " with my own worked examples"];

/// A year of classes, every one closed.
const CLOSED: [&str; 12] = [
	"Introduction to Probability and Statistics for Engineers",
	"CSE 29: Systems Programming and Software Tools",
	"Organic Chemistry II with the Thursday laboratory section",
	"Spanish 3: Preterite, Imperfect and the Subjunctive Mood",
	"Linear Algebra and Its Applications, fifth edition",
	"Discrete Mathematics for Computer Science, Winter Quarter",
	"Microeconomics: Supply, Demand and Market Failure",
	"History of the Modern Middle East since 1914",
	"Data Structures and Algorithms in Java, Section B",
	"Calculus III: Vector Calculus and Multiple Integrals",
	"Introduction to Psychology: Memory, Learning and Cognition",
	"Music Theory II: Chromatic Harmony and Voice Leading",
];

const READ_ONLY_TITLE: &str = "Bayes' rule, false positives and why a rare disease makes a good test look bad";

fn shows(cx: &mut HeadlessAppContext, window: AnyWindowHandle, id: ElementId) -> bool {
	cx.update_window(window, |_, window, _| window.try_find(id).is_some()).unwrap()
}

fn words(page: &str, thing: &str) -> ElementId {
	ElementId::Name(format!("txt:{page}:{thing}").into())
}

/// No space, and forty chats in none, the newest first.
fn forty_unsorted(now: i64) -> Snapshot {
	let mut snap = views::new_learner();
	let chat = |at: usize| LessonSummary { id: format!("chat_old_{at}").into(), title: format!("{}{}", TOPICS[at % TOPICS.len()], TRIES[at / TOPICS.len()]).into(), space_id: None, updated_at: iso(now - at as i64 * HOUR_MS).into(), folder: None };
	snap.lessons = Read::Ready((0..TOPICS.len() * TRIES.len()).map(chat).collect());
	snap
}

fn twelve_closed() -> Snapshot {
	let mut snap = views::new_learner();
	let space = |(at, name): (usize, &&str)| Space::from_summary(&json!({ "id": format!("spc_old_{at}"), "name": *name, "color": at % 8 + 1, "closed": true }));
	snap.spaces = Read::Ready(CLOSED.iter().enumerate().map(space).collect());
	snap
}

/// The lesson's chat, from before every chat had a space, under a long title, beside eight open
/// spaces.
fn read_only_chat(now: i64) -> Snapshot {
	let mut snap = with_spaces(OPEN_SPACES, now);
	if let Read::Ready(lessons) = &mut snap.lessons {
		for lesson in lessons.iter_mut().filter(|lesson| lesson.id.as_ref() == CHAT_ID) {
			(lesson.space_id, lesson.title) = (None, READ_ONLY_TITLE.into());
		}
	}
	snap
}

/// Where each part is drawn on one frame, by name, with its area: the keys, regions and words that
/// do not scroll with a page's text, whose lines wrap again at every width.
fn parts(found: &[Found]) -> Vec<(String, (String, Bounds<Pixels>))> {
	let drawn = found.iter().filter(|element| element.visible && !element.scrolls()).map(|element| (rules::region_base(&element.name), (area_of(element, found), element.bounds)));
	told_apart(drawn.filter(|(name, _)| ["ctl:", "reg:", "txt:", "cut:"].iter().any(|kind| name.starts_with(kind))))
}

/// The area of a part, where a menu's anchor (`reg:pop-key:`) is in the area of the key it holds,
/// since it is drawn as that key, a box that clips part of a key (`reg:clip:`), as a tab's tag
/// that comes and goes, in the area of the innermost key it is in, since it moves with that key,
/// and anything drawn inside `reg:corner-card` in `corner-card`, since it rides the card's glass.
fn area_of(part: &Found, found: &[Found]) -> String {
	if found.iter().any(|other| other.name == "reg:corner-card" && part.inside(other)) {
		return "corner-card".to_owned();
	}
	let key = if part.name.starts_with("reg:pop-key:") {
		found.iter().find(|other| other.name.starts_with("ctl:") && other.inside(part))
	} else if part.name.starts_with("reg:clip:") {
		found.iter().rfind(|other| other.name.starts_with("ctl:") && part.inside(other))
	} else {
		None
	};
	area(key.map_or(&part.name, |key| &key.name)).to_owned()
}

/// Names the parts of one frame in the order they were drawn: a name drawn twice is measured too,
/// its second part as `name#2`, and so on.
fn told_apart<'a, T>(drawn: impl Iterator<Item = (&'a str, T)>) -> Vec<(String, T)> {
	let mut times: HashMap<&str, usize> = HashMap::new();
	drawn
		.map(|(name, part)| {
			let time = times.entry(name).or_default();
			*time += 1;
			(if *time == 1 { name.to_owned() } else { format!("{name}#{time}") }, part)
		})
		.collect()
}

/// How many spaces' tabs the bar draws on one frame.
fn tabs_shown(elements: &[ElementSnapshot]) -> usize {
	elements.iter().filter(|element| matches!(element.path().last(), Some(ElementId::Name(name)) if name.starts_with("tab-shown:space:"))).count()
}

/// True when a part is not drawn on the next frame of the same way (for example, "N more" switching
/// to a non-interactive rider once every tab fits), cutting its run short.
fn left_mid_move(last_at: usize, track: &[(usize, Bounds<Pixels>)], widths: &[f32]) -> bool {
	let next = last_at + 1;
	next < widths.len() && !widths[next].is_nan() && !track.iter().any(|&(at, _)| at == next)
}

/// The first step where `edge` turns back over one way of a drag. When narrowing takes two lines at
/// `narrow_two_lines_at`, horizontal moves of `nav` may unfold right once after that frame and fold
/// left again as the two-line bar keeps narrowing, never turning back before or turning back again.
fn turn_back<'a>(way_steps: &'a [Moved], edge: usize, narrow_two_lines_at: Option<usize>) -> Option<&'a Moved> {
	let one_way = |slice: &'a [Moved]| -> Option<&'a Moved> {
		let went = |sign: i8| slice.iter().find(|step| step.ways[edge] == sign);
		match (went(1), went(-1)) {
			(Some(first), Some(second)) => Some(if first.at < second.at { second } else { first }),
			_ => None,
		}
	};
	let Some(two_at) = narrow_two_lines_at.filter(|_| edge < 2) else {
		return one_way(way_steps);
	};
	let split = way_steps.partition_point(|step| step.at < two_at);
	if split == way_steps.len() {
		return one_way(way_steps);
	}
	if let Some(back) = one_way(&way_steps[..split]) {
		return Some(back);
	}
	// After taking two lines, allow at most one rightward unfold burst followed by leftward folding.
	let mut runs: Vec<(i8, &'a Moved)> = Vec::new();
	for step in &way_steps[split..] {
		let sign = step.ways[edge];
		if sign != 0 && runs.last().map(|(s, _)| *s) != Some(sign) {
			runs.push((sign, step));
		}
	}
	match runs.as_slice() {
		[] | [_] | [(-1, _), (1, _)] | [(1, _), (-1, _)] | [(-1, _), (1, _), (-1, _)] => None,
		[(1, _), (-1, _), (_, back), ..] | [(-1, _), (1, _), (-1, _), (_, back), ..] => Some(back),
		_ => None,
	}
}

/// The area a part's name says it belongs to: its second segment, so `ctl:nav:space-a` is in `nav`.
fn area(name: &str) -> &str {
	let name = name.split_once('#').map_or(name, |(base, _)| base);
	name.split(':').nth(1).unwrap_or(name)
}

/// How far a part moved beyond following the window's edge (`edge_delta` across): across, what goes
/// past the edge's step or opposite to it; down, all of it. Its larger corner counts, so a part
/// that grows is seen too.
fn beyond_the_edge(a: Bounds<Pixels>, b: Bounds<Pixels>, edge_delta: f32) -> f32 {
	let (lo, hi) = (edge_delta.min(0.), edge_delta.max(0.));
	let corner = |from: gpui_kit::Point<Pixels>, to: gpui_kit::Point<Pixels>| {
		let dx = f32::from(to.x - from.x);
		(dx - hi).max(lo - dx).max(0.).hypot(f32::from(to.y - from.y))
	};
	corner(a.origin, b.origin).max(corner(a.bottom_right(), b.bottom_right()))
}

const EDGES: [&str; 4] = ["left", "right", "top", "bottom"];

/// Which way each edge of a part went between two frames: 1 right or down, -1 left or up, 0 still
/// or, across, only following the window's edge (`edge_delta`).
fn ways(a: Bounds<Pixels>, b: Bounds<Pixels>, edge_delta: f32) -> [i8; 4] {
	let (lo, hi) = (edge_delta.min(0.), edge_delta.max(0.));
	let way = |moved: Pixels, (lo, hi): (f32, f32)| {
		let moved = f32::from(moved);
		if moved > hi + WAY {
			1
		} else if moved < lo - WAY {
			-1
		} else {
			0
		}
	};
	[way(b.left() - a.left(), (lo, hi)), way(b.right() - a.right(), (lo, hi)), way(b.top() - a.top(), (0., 0.)), way(b.bottom() - a.bottom(), (0., 0.))]
}

/// A part's move from one frame to the next: the frame it ends on, how far beyond the edge, which
/// way each of its edges went, and whether the part was drawn on the frame before the move began.
struct Moved {
	at: usize,
	by: f32,
	ways: [i8; 4],
	drawn_before: bool,
}

/// What the bar showed on one frame of a drag: the window's width, how many spaces' tabs it drew,
/// how many of their tags, each tab's name by the width of its box, and its height.
struct BarFrame {
	width: f32,
	tabs: usize,
	tags: usize,
	names: Vec<(String, f32)>,
	height: f32,
}

/// Each part's area, and its place on each frame it was drawn, by the frame's number.
type Tracks = HashMap<String, (String, Vec<(usize, Bounds<Pixels>)>)>;

/// One drag's measure: every breach, and the numbers a passing drag is reported by.
#[derive(Default)]
struct Drag {
	breaches: Vec<String>,
	frames: usize,
	parts: usize,
	/// Moves past a nudge, and the largest share of one that a single frame carried.
	moves: usize,
	largest_share: f32,
	/// The most a part moved beyond the window's edge in one frame, a nudge included.
	largest_step: f32,
	/// Moves of parts that arrived on their way.
	rides: usize,
	/// Frames where the top bar's height was found.
	bar_frames: usize,
	/// Fewest space tabs counted on any frame of the drag.
	min_tabs: Option<usize>,
	/// Frame index in `widths` where narrowing took two lines; `nav` unfolds tabs once right after
	/// and then folds them again as the two-line bar narrows.
	narrow_two_lines_at: Option<usize>,
}

impl Drag {
	/// Measures every part's moves over a drag from its `tracks`, with `widths` each frame's width
	/// and NaN for the rest between the two ways, which is no frame.
	fn measure(&mut self, page: &str, tracks: &Tracks, widths: &[f32]) {
		self.frames = widths.iter().filter(|width| !width.is_nan()).count();
		self.parts = tracks.len();
		let mut moves: Vec<(&str, &str, Vec<Moved>)> = tracks.iter().map(|(name, (area, track))| (name.as_str(), area.as_str(), self.steps(page, name, track, widths))).collect();
		moves.sort_by(|a, b| a.0.cmp(b.0));
		// The most a part already drawn moved on each frame, by area: the move a part that arrives
		// there rides.
		let mut most: HashMap<&str, Vec<f32>> = HashMap::new();
		for (_, area, steps) in &moves {
			let of_area = most.entry(area).or_insert_with(|| vec![0.; widths.len()]);
			for step in steps.iter().filter(|step| step.drawn_before) {
				of_area[step.at] = of_area[step.at].max(step.by);
			}
		}
		for (name, area, steps) in &moves {
			for way_steps in steps.chunk_by(|a, b| !widths[a.at + 1..b.at].iter().any(|w| w.is_nan())) {
				for (edge, side) in EDGES.iter().enumerate() {
					let turned = turn_back(way_steps, edge, (*area == "nav").then_some(self.narrow_two_lines_at).flatten());
					if let Some(back) = turned {
						self.breaches.push(format!("{page}: {name}'s {side} edge turned back by {} in a move from {} to {}", widths[back.at], widths[way_steps[0].at], widths[way_steps[way_steps.len() - 1].at]));
					}
				}
			}
			let track = &tracks[*name].1;
			let mut run: Vec<&Moved> = Vec::new();
			let mut arrived = false;
			for (i, step) in steps.iter().enumerate() {
				let follows = i > 0 && steps[i - 1].at + 1 == step.at;
				if !run.is_empty() && (step.by <= 0.5 || !follows) {
					let left = left_mid_move(run.last().map_or(0, |s| s.at), track, widths);
					self.run(page, name, &run, (arrived, left), (&most[area], widths));
					run.clear();
				}
				if step.by > 0.5 {
					arrived = if run.is_empty() { !step.drawn_before } else { arrived };
					run.push(step);
				}
			}
			if !run.is_empty() {
				let left = left_mid_move(run.last().map_or(0, |s| s.at), track, widths);
				self.run(page, name, &run, (arrived, left), (&most[area], widths));
			}
		}
	}

	/// Over one way of a drag, from the bar at rest before it and on each frame: getting wider, a
	/// frame that shows fewer tabs or tags than the one before, or a tab's name shorter; and a bar
	/// that changes between one line and two more than once. Past the middle of the heights of `one`
	/// line and `two`, the bar counts as two lines.
	fn bar(&mut self, page: &str, way: &str, frames: &[BarFrame], (one, two): (f32, f32)) {
		for frame in frames {
			if frame.height <= 0. {
				self.breaches.push(format!("{page}, getting {way}: the top bar was not found at {}", frame.width));
			} else {
				self.bar_frames += 1;
			}
			self.min_tabs = Some(self.min_tabs.map_or(frame.tabs, |min| min.min(frame.tabs)));
		}
		for pair in frames.windows(2).filter(|pair| pair[1].width > pair[0].width) {
			let (narrow, wide) = (&pair[0], &pair[1]);
			let fewer = |what: &str, (was, now): (usize, usize)| format!("{page}, getting {way}: {was} {what} shown at {} but {now} at {}, a wider window", narrow.width, wide.width);
			if wide.tabs < narrow.tabs {
				self.breaches.push(fewer("tabs", (narrow.tabs, wide.tabs)));
			}
			if wide.tags < narrow.tags {
				self.breaches.push(fewer("tags", (narrow.tags, wide.tags)));
			}
			for (name, was) in &narrow.names {
				if let Some((_, now)) = wide.names.iter().find(|(other, _)| other == name)
					&& *now < was - WAY
				{
					self.breaches.push(format!("{page}, getting {way}: {name} is {was:.1} wide at {} but {now:.1} at {}, a wider window", narrow.width, wide.width));
				}
			}
		}
		let middle = (one + two) / 2.;
		let changes: Vec<String> = frames.windows(2).filter(|pair| (pair[0].height > middle) != (pair[1].height > middle)).map(|pair| pair[1].width.to_string()).collect();
		if changes.len() > 1 {
			self.breaches.push(format!("{page}, getting {way}: the bar changed between one line and two {} times, by {}", changes.len(), changes.join(", ")));
		}
	}

	/// The moves of the part `name` between the frames it was drawn on. A part missing for a frame
	/// or two between them blinked, which is a breach, its move measured across the gap.
	fn steps(&mut self, page: &str, name: &str, track: &[(usize, Bounds<Pixels>)], widths: &[f32]) -> Vec<Moved> {
		let mut steps = Vec::new();
		for i in 1..track.len() {
			let ((began, from), (at, to)) = (track[i - 1], track[i]);
			let missing = at - began - 1;
			if widths[began + 1..at].iter().any(|width| width.is_nan()) {
				continue;
			}
			let edge_delta = widths[at] - widths[began];
			if missing > 0 {
				if missing <= 2 {
					let by = beyond_the_edge(from, to, edge_delta);
					self.breaches.push(format!("{page}: {name} was missing for {missing} frames by {} and came back {by:.1} beyond the edge", widths[began + 1]));
				}
				continue;
			}
			// Every part is drawn at rest before the first frame of a way.
			let drawn_before = began == 0 || widths[began - 1].is_nan() || (i >= 2 && track[i - 2].0 + 1 == began);
			steps.push(Moved { at, by: beyond_the_edge(from, to, edge_delta), ways: ways(from, to, edge_delta), drawn_before });
		}
		steps
	}

	/// A run of frames in which `name` moved beyond the edge. A part that `arrived` on its way, as
	/// a tab unfolding while the row moves, rides a move whose start it never saw: on its first
	/// frame it may move with the parts of its area already drawn, never more, and after that it is
	/// held to the rule every part is. A part that `left` the screen mid-move (such as "N more"
	/// switching to a non-interactive rider once every tab fits) is held to its area's move on each
	/// frame instead of the whole-move share. `most` is that move by frame, `widths` each frame's
	/// width.
	fn run(&mut self, page: &str, name: &str, run: &[&Moved], (arrived, left): (bool, bool), (most, widths): (&[f32], &[f32])) {
		self.largest_step = run.iter().fold(self.largest_step, |largest, step| largest.max(step.by));
		let run = match run.split_first() {
			Some((first, rest)) if arrived => {
				self.rides += 1;
				if first.by > most[first.at] + 0.5 {
					self.breaches.push(format!("{page}: {name} arrived on its way and moved {:.1} in one frame by {}, more than any part of its area already there ({:.1})", first.by, widths[first.at], most[first.at]));
				}
				rest
			}
			_ => run,
		};
		let total = run.iter().map(|step| step.by).sum::<f32>();
		if total <= NUDGE {
			return;
		}
		if left {
			if let Some(step) = run.iter().find(|step| step.by > most[step.at] + 0.5) {
				self.breaches.push(format!("{page}: {name} left mid-move after moving {:.1} in one frame by {}, more than any part of its area ({:.1})", step.by, widths[step.at], most[step.at]));
			}
			return;
		}
		let (peak_at, peak) = run.iter().fold((0, 0.), |best, step| if step.by > best.1 { (step.at, step.by) } else { best });
		self.moves += 1;
		self.largest_share = self.largest_share.max(peak / total);
		if peak > SHARE * total {
			self.breaches.push(format!("{page}: {name} moved {peak:.1} of a {total:.1} point move in one frame, by {}", widths[peak_at]));
		}
	}
}

/// Drags the window's edge from the narrowest width to the widest and back, a step a frame. Names
/// every frame that breaks a rule, every part that changes place in one frame, and an end that
/// breaks a layout rule or asks for frames at rest. With a `sheet` open, the rules read the sheet
/// alone, since it covers the page on purpose, and at rest whether it still hangs where it should.
fn drag(cx: &mut HeadlessAppContext, window: AnyWindowHandle, page: &str, sheet: Option<&str>) -> Drag {
	let wider: Vec<f32> = (0..=((WIDEST - NARROWEST) / STEP) as usize).map(|at| NARROWEST + STEP * at as f32).collect();
	let narrower: Vec<f32> = wider.iter().rev().copied().collect();
	let mut drag = Drag::default();
	let mut tracks = Tracks::new();
	let mut widths = Vec::new();
	let heights = cx.update(|cx| {
		let size = &cx.look().tokens.size;
		(f32::from(size.bar_h), f32::from(size.bar_h_narrow))
	});
	for (way, steps) in [("wider", wider), ("narrower", narrower)] {
		// The bar at rest before the way, then on each of its frames.
		let way_start = widths.len();
		let mut bar = vec![bar_frame(cx, window, steps[0])];
		for &width in &steps[1..] {
			resize_now(cx, window, width);
			next_frame(cx, window);
			bar.push(bar_frame(cx, window, width));
			let (found, viewport) = cx.update_window(window, |_, window, _| (Found::all(&window.elements()), window.viewport_size())).unwrap();
			let found = match sheet {
				Some(region) => rules::within(found, region),
				None => found,
			};
			drag.breaches.extend(drawn_breaches(&found, viewport).into_iter().map(|breach| format!("{page} at {width}, getting {way}: {breach}")));
			for (name, (area, bounds)) in parts(&found) {
				tracks.entry(name).or_insert_with(|| (area, Vec::new())).1.push((widths.len(), bounds));
			}
			widths.push(width);
		}
		if way == "narrower" {
			let middle = (heights.0 + heights.1) / 2.;
			if let Some(at) = bar.windows(2).position(|pair| pair[0].height <= middle && pair[1].height > middle) {
				drag.narrow_two_lines_at = Some(way_start + at);
			}
		}
		// The rest between the two ways is no frame of the drag.
		widths.push(f32::NAN);
		drag.bar(page, way, &bar, heights);
		let end = steps[steps.len() - 1];
		settle(cx, window);
		let at_rest = match sheet {
			Some(region) => {
				let (found, viewport) = cx.update_window(window, |_, window, _| (Found::all(&window.elements()), window.viewport_size())).unwrap();
				[rules::hanging(&found, viewport), rules::key_in_sight(&found), drawn_breaches(&rules::within(found, region), viewport)].concat()
			}
			None => check_frame_rules(cx, window, Width::of(px(end))),
		};
		drag.breaches.extend(at_rest.into_iter().map(|breach| format!("{page} at rest at {end}: {breach}")));
		let asked = frames_asked_at_rest(cx, window);
		if asked > 0 {
			drag.breaches.push(format!("{page} at rest at {end} asks for {asked} frames"));
		}
	}
	drag.measure(page, &tracks, &widths);
	eprintln!(
		"{page}: {} frames, {} parts, {} moves past a nudge, the largest share of a move in one frame {:.2}, the most beyond the edge in one frame {:.1} points, {} parts arrived on their way",
		drag.frames, drag.parts, drag.moves, drag.largest_share, drag.largest_step, drag.rides
	);
	drag
}

/// The bar as drawn now, at the window's `width`.
fn bar_frame(cx: &mut HeadlessAppContext, window: AnyWindowHandle, width: f32) -> BarFrame {
	cx.update_window(window, |_, window, _| {
		let elements = window.elements();
		let height = window.try_find(reg("top-bar")).map_or(0., |bar| f32::from(bar.bounds().size.height));
		let named = |el: &&ElementSnapshot| match el.path().last() {
			Some(ElementId::Name(name)) => Some(name.to_string()),
			_ => None,
		};
		let tags = elements.iter().filter_map(|el| named(&el)).filter(|name| name.starts_with("txt:nav:work-") || name.starts_with("txt:nav:days-")).count();
		let names = elements.iter().filter_map(|el| named(&el).filter(|name| name.starts_with("cut:nav:space-")).map(|name| (name, f32::from(el.bounds().size.width)))).collect();
		BarFrame { width, tabs: tabs_shown(&elements), tags, names, height }
	})
	.unwrap()
}

/// The drag measured every frame and at least `fewest_parts` parts, and found no breach.
fn holds(drag: &Drag, page: &str, fewest_parts: usize) {
	let frames = 2 * ((WIDEST - NARROWEST) / STEP) as usize;
	assert_eq!(drag.frames, frames, "{page}: the drag measured {} of its {frames} frames", drag.frames);
	assert!(drag.parts >= fewest_parts, "{page}: the drag measured {} parts, fewer than the {fewest_parts} it draws", drag.parts);
	let listed = drag.breaches.iter().take(LISTED).cloned().collect::<Vec<_>>().join("\n");
	assert!(drag.breaches.is_empty(), "{page}, {} breaches while its window's edge was dragged:\n{listed}", drag.breaches.len());
}

#[test]
fn the_plus_page_with_no_space_holds_through_a_drag() {
	let (mut cx, window, frame) = open(NARROWEST, |_| views::new_learner(), Place::NewSpace);
	cx.update(|cx| {
		let ask = frame.read(cx).ask_page().clone();
		ask.update(cx, |page, cx| page.set_fixture(AskFixture { models: sample_models(), health: unhealthy_setup() }, cx));
	});
	settle(&mut cx, window);
	settle(&mut cx, window);
	assert!(shows(&mut cx, window, words("new-space", "line")) && shows(&mut cx, window, reg("study:setup-foot")), "the \"+\" page with no space and its sign-in card");
	holds(&drag(&mut cx, window, "the \"+\" page with no space", None), "the \"+\" page with no space", 20);
}

#[test]
fn the_plus_page_with_closed_spaces_holds_through_a_drag() {
	let (mut cx, window, _) = open(NARROWEST, |_| twelve_closed(), Place::NewSpace);
	settle(&mut cx, window);
	assert!(shows(&mut cx, window, ctl("new-space", "reopen-spc_old_11")), "the \"+\" page lists the twelve closed spaces");
	holds(&drag(&mut cx, window, "the \"+\" page with closed spaces", None), "the \"+\" page with closed spaces", 40);
}

#[test]
fn the_plus_page_with_unsorted_chats_holds_through_a_drag() {
	let now = clock::now_ms();
	let (mut cx, window, _) = open(NARROWEST, move |_| forty_unsorted(now), Place::NewSpace);
	settle(&mut cx, window);
	assert!(shows(&mut cx, window, ctl("new-space", "unsorted-chats")), "the \"+\" page shows Unsorted chats");
	holds(&drag(&mut cx, window, "the \"+\" page with unsorted chats", None), "the \"+\" page with unsorted chats", 15);
}

#[test]
fn the_unsorted_chats_list_holds_through_a_drag() {
	let now = clock::now_ms();
	let (mut cx, window, _) = open(NARROWEST, move |_| forty_unsorted(now), Place::NewSpace);
	settle(&mut cx, window);
	click_in_sight(&mut cx, window, ctl("new-space", "unsorted-chats"));
	settle(&mut cx, window);
	assert!(shows(&mut cx, window, reg("sheet:search")) && shows(&mut cx, window, ctl("search", "lesson-chat_old_0")), "the Unsorted chats list opens");
	holds(&drag(&mut cx, window, "the Unsorted chats list", Some("reg:sheet:search")), "the Unsorted chats list", 3);
	assert!(shows(&mut cx, window, reg("sheet:search")), "the Unsorted chats list closed during the drag");
}

#[test]
fn a_read_only_chat_holds_through_a_drag() {
	let now = clock::now_ms();
	let (mut cx, window, frame) = open(NARROWEST, move |_| read_only_chat(now), Place::SavedLesson(CHAT_ID.into()));
	let page = load_arrival(&mut cx, &frame);
	cx.update(|cx| {
		page.update(cx, |page, cx| {
			page.apply_record(LessonRecord { title: READ_ONLY_TITLE.into(), space_id: None, ..lesson_fixture::arrival_record() }, false, cx);
			// A page with no app keeps the space it was opened in, and this chat has none.
			page.space = None;
		});
	});
	settle(&mut cx, window);
	assert!(shows(&mut cx, window, words("lesson", "read-only-line")) && shows(&mut cx, window, ctl("lesson", "move-to-space")), "the read-only chat with its foot");
	holds(&drag(&mut cx, window, "a read-only chat", None), "a read-only chat", 30);
}

#[test]
fn a_space_page_among_five_with_real_class_names_holds_through_a_drag() {
	let now = clock::now_ms();
	let (mut cx, window, _) = open_whole_in(size(px(NARROWEST), px(HEIGHT)), move |_| long_named(5, now), first_space());
	settle(&mut cx, window);
	holds(&drag(&mut cx, window, "a space's page among five with real class names", None), "a space's page among five with real class names", 40);
}

#[test]
fn a_space_page_beside_seven_others_holds_through_a_drag() {
	let now = clock::now_ms();
	let (mut cx, window, _) = open_whole_in(size(px(NARROWEST), px(HEIGHT)), move |_| with_spaces(OPEN_SPACES, now), Place::Space { id: "spc_prob".into(), page: SpacePage::Progress });
	settle(&mut cx, window);
	assert!(shows(&mut cx, window, ctl("nav", "more-spaces")), "some of the eight tabs fold at the narrowest width");
	let swept = drag(&mut cx, window, "a space's page beside seven others", None);
	holds(&swept, "a space's page beside seven others", 40);
	let expected_bar = 2 * (((WIDEST - NARROWEST) / STEP) as usize + 1);
	assert_eq!(swept.bar_frames, expected_bar, "the top bar's height was not found on every frame");
	assert!(swept.min_tabs.is_some_and(|tabs| tabs >= 1), "no space tab was counted on a frame of the drag: {:?}", swept.min_tabs);
}

/// A made-up drag the measure must fail: a part elsewhere that jumps, a tab that arrives and moves
/// faster than its row even though that jump moved more on the same frame, and a part that blinks
/// out for a frame. The row itself, following the edge with a little more each frame, holds.
#[test]
fn a_made_up_drag_breaches_on_a_jump_a_tab_that_outruns_its_row_and_a_blink() {
	use gpui_kit::{point, size};

	let at = |x: f32| Bounds::new(point(px(x), px(10.)), size(px(40.), px(20.)));
	let track = |places: &[(usize, f32)]| places.iter().map(|&(frame, x)| (frame, at(x))).collect::<Vec<_>>();
	let widths: Vec<f32> = (0..8).map(|frame| 650. + STEP * frame as f32).collect();
	let mut tracks = Tracks::new();
	tracks.insert("ctl:nav:space-a".to_owned(), (area("ctl:nav:space-a").to_owned(), track(&[(0, 100.), (1, 120.), (2, 140.), (3, 160.), (4, 180.), (5, 200.), (6, 220.), (7, 240.)])));
	tracks.insert("ctl:nav:space-b".to_owned(), (area("ctl:nav:space-b").to_owned(), track(&[(2, 300.), (3, 380.), (4, 400.), (5, 420.), (6, 440.), (7, 460.)])));
	tracks.insert("ctl:page:jump".to_owned(), (area("ctl:page:jump").to_owned(), track(&[(0, 500.), (1, 500.), (2, 500.), (3, 700.), (4, 700.), (5, 700.), (6, 700.), (7, 700.)])));
	tracks.insert("txt:page:blink".to_owned(), (area("txt:page:blink").to_owned(), track(&[(0, 50.), (1, 50.), (2, 50.), (4, 50.), (5, 50.), (6, 50.), (7, 50.)])));
	let mut drag = Drag::default();
	drag.measure("a made-up page", &tracks, &widths);
	let breached = |name: &str| drag.breaches.iter().filter(|breach| breach.starts_with(&format!("a made-up page: {name} "))).count();
	assert_eq!(
		[breached("ctl:page:jump"), breached("ctl:nav:space-b"), breached("txt:page:blink"), breached("ctl:nav:space-a")],
		[1, 1, 1, 0],
		"the jump, the tab that outran its row and the blink each breach once, and the row holds: {:?}",
		drag.breaches
	);
	assert_eq!((drag.frames, drag.parts), (8, 4));
}

/// A tab that arrived on its way is exempt only on its first frame: a jump after that breaches.
#[test]
fn a_tab_that_arrived_is_held_to_the_rule_after_its_first_frame() {
	use gpui_kit::{point, size};

	let at = |x: f32| Bounds::new(point(px(x), px(10.)), size(px(40.), px(20.)));
	let widths: Vec<f32> = (0..6).map(|frame| 650. + STEP * frame as f32).collect();
	let mut tracks = Tracks::new();
	tracks.insert("ctl:nav:space-a".to_owned(), (area("ctl:nav:space-a").to_owned(), [(0, 100.), (1, 140.), (2, 180.), (3, 220.), (4, 260.), (5, 300.)].map(|(frame, x)| (frame, at(x))).to_vec()));
	tracks.insert("ctl:nav:space-b".to_owned(), (area("ctl:nav:space-b").to_owned(), [(1, 400.), (2, 440.), (3, 480.), (4, 600.), (5, 610.)].map(|(frame, x)| (frame, at(x))).to_vec()));
	let mut drag = Drag::default();
	drag.measure("a made-up page", &tracks, &widths);
	assert_eq!(drag.breaches.len(), 1, "{:?}", drag.breaches);
	assert!(drag.breaches[0].starts_with("a made-up page: ctl:nav:space-b moved 110.0 of a"), "{:?}", drag.breaches);
}

/// A name drawn twice on one frame is measured twice, by draw order.
#[test]
fn a_name_drawn_twice_is_told_apart_by_draw_order() {
	use gpui_kit::{point, size};

	let at = |x: f32| Bounds::new(point(px(x), px(0.)), size(px(10.), px(10.)));
	let named: Vec<String> = told_apart([("ctl:nav:a", at(0.)), ("txt:nav:b", at(20.)), ("ctl:nav:a", at(40.)), ("ctl:nav:a", at(60.))].into_iter()).into_iter().map(|(name, _)| name).collect();
	assert_eq!(named, ["ctl:nav:a", "txt:nav:b", "ctl:nav:a#2", "ctl:nav:a#3"]);
	assert_eq!(area("ctl:nav:a#2"), "nav");
}

/// A drag that measured nothing does not hold.
#[test]
#[should_panic(expected = "the drag measured 0 of its 312 frames")]
fn a_drag_that_measured_nothing_does_not_hold() {
	holds(&Drag::default(), "an empty page", 1);
}

/// A part whose edge goes right and then left in one move turns back, and a part that only keeps
/// on its way does not.
#[test]
fn an_edge_that_turns_back_in_a_move_breaches() {
	use gpui_kit::{point, size};

	let at = |x: f32| Bounds::new(point(px(x), px(10.)), size(px(40.), px(20.)));
	let widths: Vec<f32> = (0..5).map(|frame| 650. + STEP * frame as f32).collect();
	let mut tracks = Tracks::new();
	tracks.insert("ctl:nav:plus".to_owned(), (area("ctl:nav:plus").to_owned(), [(0, 100.), (1, 130.), (2, 160.), (3, 140.), (4, 120.)].map(|(frame, x)| (frame, at(x))).to_vec()));
	tracks.insert("ctl:nav:more".to_owned(), (area("ctl:nav:more").to_owned(), [(0, 300.), (1, 330.), (2, 360.), (3, 390.), (4, 420.)].map(|(frame, x)| (frame, at(x))).to_vec()));
	let mut drag = Drag::default();
	drag.measure("a made-up page", &tracks, &widths);
	let turned: Vec<&String> = drag.breaches.iter().filter(|breach| breach.contains("edge turned back")).collect();
	assert_eq!(turned.len(), 2, "the plus key's left and right edges turn back, the more key's do not: {:?}", drag.breaches);
	assert!(turned.iter().all(|breach| breach.starts_with("a made-up page: ctl:nav:plus's ")), "{turned:?}");
}

/// A slow horizontal turn-back against the widening edge (+16, +16, pause, -6, -6) and a slow
/// vertical turn-back (+6, +6, pause, -6, -6) both breach over the whole way, while a part only
/// following the edge (+5 a frame) holds.
#[test]
fn a_slow_turn_back_across_a_pause_breaches() {
	use gpui_kit::{point, size};

	let at = |x: f32, y: f32| Bounds::new(point(px(x), px(y)), size(px(40.), px(20.)));
	let widths: Vec<f32> = (0..6).map(|frame| 650. + STEP * frame as f32).collect();
	let mut tracks = Tracks::new();
	tracks.insert("ctl:nav:across".to_owned(), (area("ctl:nav:across").to_owned(), [(0, 100.), (1, 116.), (2, 132.), (3, 132.), (4, 126.), (5, 120.)].map(|(f, x)| (f, at(x, 10.))).to_vec()));
	tracks.insert("ctl:nav:down".to_owned(), (area("ctl:nav:down").to_owned(), [(0, 10.), (1, 16.), (2, 22.), (3, 22.), (4, 16.), (5, 10.)].map(|(f, y)| (f, at(300., y))).to_vec()));
	tracks.insert("ctl:nav:follows".to_owned(), (area("ctl:nav:follows").to_owned(), [(0, 200.), (1, 205.), (2, 210.), (3, 215.), (4, 220.), (5, 225.)].map(|(f, x)| (f, at(x, 10.))).to_vec()));
	let mut drag = Drag::default();
	drag.measure("a made-up page", &tracks, &widths);
	let turned = |name: &str| drag.breaches.iter().filter(|b| b.starts_with(&format!("a made-up page: {name}'s ")) && b.contains("edge turned back")).count();
	assert_eq!([turned("ctl:nav:across"), turned("ctl:nav:down"), turned("ctl:nav:follows")], [2, 2, 0], "{:?}", drag.breaches);
}

/// Getting wider, a frame that shows fewer tabs breaches, and so does a bar that goes to two lines
/// and back to one; a bar that changes once does not. Getting narrower, a bar that takes two lines
/// and shows more tabs does not breach, and one that changes twice does.
#[test]
fn fewer_tabs_on_a_wider_window_and_a_second_change_of_form_breach() {
	let frame = |width: f32, tabs: usize, height: f32| BarFrame { width, tabs, tags: 0, names: Vec::new(), height };
	let mut drag = Drag::default();
	drag.bar("once", "wider", &[frame(1060., 2, 96.), frame(1070., 3, 72.), frame(1080., 3, 48.), frame(1090., 4, 48.)], (48., 96.));
	assert!(drag.breaches.is_empty(), "{:?}", drag.breaches);
	drag.bar("flipped", "wider", &[frame(1070., 3, 48.), frame(1080., 1, 48.), frame(1090., 1, 96.), frame(1220., 2, 48.)], (48., 96.));
	assert_eq!(
		drag.breaches,
		["flipped, getting wider: 3 tabs shown at 1070 but 1 at 1080, a wider window", "flipped, getting wider: the bar changed between one line and two 2 times, by 1090, 1220"]
	);
	let mut narrower = Drag::default();
	narrower.bar("narrowing", "narrower", &[frame(1090., 4, 48.), frame(1080., 3, 48.), frame(1070., 5, 96.), frame(1060., 5, 96.)], (48., 96.));
	assert!(narrower.breaches.is_empty(), "{:?}", narrower.breaches);
	narrower.bar("back", "narrower", &[frame(1090., 4, 48.), frame(1080., 5, 96.), frame(1070., 3, 48.)], (48., 96.));
	assert_eq!(narrower.breaches, ["back, getting narrower: the bar changed between one line and two 2 times, by 1080, 1070"]);
}

/// Getting wider, a frame that shows fewer tags or a tab's name shorter breaches; a name that grows,
/// more tags, and a name that leaves with its tab do not. Getting narrower, both may.
#[test]
fn fewer_tags_or_a_shorter_name_on_a_wider_window_breach() {
	let frame = |width: f32, tags: usize, names: &[(&str, f32)]| BarFrame { width, tabs: 3, tags, names: names.iter().map(|(name, width)| ((*name).to_owned(), *width)).collect(), height: 48. };
	let mut drag = Drag::default();
	drag.bar("growing", "wider", &[frame(1300., 2, &[("a", 140.), ("b", 140.)]), frame(1310., 3, &[("a", 145.), ("b", 140.)]), frame(1320., 3, &[("a", 150.)])], (48., 96.));
	assert!(drag.breaches.is_empty(), "{:?}", drag.breaches);
	drag.bar("shrinking", "wider", &[frame(1300., 3, &[("a", 150.)]), frame(1310., 2, &[("a", 140.)])], (48., 96.));
	assert_eq!(drag.breaches, ["shrinking, getting wider: 3 tags shown at 1300 but 2 at 1310, a wider window", "shrinking, getting wider: a is 150.0 wide at 1300 but 140.0 at 1310, a wider window"]);
	let mut narrower = Drag::default();
	narrower.bar("narrowing", "narrower", &[frame(1310., 3, &[("a", 150.)]), frame(1300., 2, &[("a", 140.)])], (48., 96.));
	assert!(narrower.breaches.is_empty(), "{:?}", narrower.breaches);
}
