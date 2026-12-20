//! Pure timing and stateful animation helpers for the Knowledge Graph's constellation reveal
//! and detail slip travel.

use std::cell::RefCell;
use std::collections::HashMap;
use std::time::{Duration, Instant};

use gpui_kit::{App, Pixels, SharedString, Window, px};

use crate::derive::graph_layout::Sky;
use crate::look::moves::{Curve, Move};
use crate::motion::{self, Travel};
use crate::motion::moment::Moment;

/// From the leftmost cluster to the rightmost, in ms.
pub(crate) const REVEAL_SWEEP_MS: u64 = 420;
/// Each cluster's fade-in length (`--lh-dur-slow`).
pub(crate) const REVEAL_CLUSTER_MS: u64 = 220;
/// Delay of a cluster's name after its core.
pub(crate) const REVEAL_NAME_AFTER_MS: u64 = 40;
/// Delay of a connecting line after the later of its two endpoint clusters.
pub(crate) const REVEAL_LINE_AFTER_MS: u64 = 200;
/// Length of a connecting line's start-to-end draw.
pub(crate) const REVEAL_LINE_MS: u64 = 220;
/// Slack before the reveal ends so no line is cut short (`SLACK`).
pub(crate) const REVEAL_SLACK_MS: u64 = 40;
/// Total constellation reveal window (`420 + 200 + 220 + 40 = 880 ms`).
pub(crate) const REVEAL_MS: u64 = REVEAL_SWEEP_MS + REVEAL_LINE_AFTER_MS + REVEAL_LINE_MS + REVEAL_SLACK_MS;

/// Link chips step in 20 ms apart; topic moons 15 ms apart; capped by 160 ms.
pub(crate) const CHIP_GAP_MS: u64 = 20;
pub(crate) const MOON_GAP_MS: u64 = 15;
pub(crate) const LAST_BY_MS: u64 = 160;

/// Maps each topic cluster's horizontal position linearly across `0..=420 ms`.
pub(crate) fn cluster_delays(sky: &Sky) -> HashMap<String, u64> {
	if sky.clusters.is_empty() {
		return HashMap::new();
	}
	let x0 = sky.clusters.iter().map(|k| k.cx).fold(f32::INFINITY, f32::min);
	let x1 = sky.clusters.iter().map(|k| k.cx).fold(f32::NEG_INFINITY, f32::max);
	let span = (x1 - x0).max(1.);
	sky.clusters
		.iter()
		.map(|k| (k.topic_id.clone(), (((k.cx - x0) / span) * REVEAL_SWEEP_MS as f32).round() as u64))
		.collect()
}

/// Fade-in opacity (`0..=1`) for a cluster or its name at `elapsed_ms` starting at `delay_ms`.
pub(crate) fn cluster_reveal_alpha(elapsed_ms: f32, delay_ms: u64, reduced: bool) -> f32 {
	if reduced {
		return 1.;
	}
	let active = elapsed_ms - delay_ms as f32;
	if active <= 0. {
		return 0.;
	}
	if active >= REVEAL_CLUSTER_MS as f32 {
		return 1.;
	}
	motion::easing(Curve::EASE_OUT).sample((active / REVEAL_CLUSTER_MS as f32).clamp(0., 1.))
}

/// When a connecting line starts drawing after both endpoints appear.
pub(crate) fn line_delay_ms(from_delay: u64, to_delay: u64) -> u64 {
	from_delay.max(to_delay) + REVEAL_LINE_AFTER_MS
}

/// Start-to-end draw progress (`0..=1`) for a connecting topic edge.
pub(crate) fn line_reveal_progress(elapsed_ms: f32, from_delay: u64, to_delay: u64, reduced: bool) -> f32 {
	if reduced {
		return 1.;
	}
	let start = line_delay_ms(from_delay, to_delay) as f32;
	let active = elapsed_ms - start;
	if active <= 0. {
		return 0.;
	}
	if active >= REVEAL_LINE_MS as f32 {
		return 1.;
	}
	motion::easing(Curve::EASE_OUT).sample((active / REVEAL_LINE_MS as f32).clamp(0., 1.))
}

/// Stagger delay for the `index`-th link chip or topic moon, capped at `LAST_BY_MS` (`160 ms`).
pub(crate) fn step_delay_ms(index: usize, gap_ms: u64) -> u64 {
	((index as u64).saturating_mul(gap_ms)).min(LAST_BY_MS)
}

/// Vertical slip travel duration scaled by height: `220–320 ms` entering, `110–160 ms` leaving.
pub(crate) fn slip_travel_ms(height_px: f32, entering: bool) -> u64 {
	let share = ((height_px - 160.) / 240.).clamp(0., 1.);
	if entering {
		(220. + share * 100.).round() as u64
	} else {
		(110. + share * 50.).round() as u64
	}
}

/// Snapshot passed to the constellation canvas painter for the opening reveal.
#[derive(Clone)]
pub(crate) struct ConstellationReveal {
	pub(crate) delays: HashMap<String, u64>,
	pub(crate) elapsed_ms: f32,
	pub(crate) reduced: bool,
}

impl ConstellationReveal {
	pub(crate) fn active(&self) -> bool {
		!self.reduced && self.elapsed_ms < REVEAL_MS as f32
	}

	pub(crate) fn cluster_alpha(&self, topic_id: &str) -> f32 {
		if !self.active() {
			return 1.;
		}
		let delay = self.delays.get(topic_id).copied().unwrap_or(0);
		cluster_reveal_alpha(self.elapsed_ms, delay, self.reduced)
	}

	pub(crate) fn name_alpha(&self, topic_id: &str) -> f32 {
		if !self.active() {
			return 1.;
		}
		let delay = self.delays.get(topic_id).copied().unwrap_or(0) + REVEAL_NAME_AFTER_MS;
		cluster_reveal_alpha(self.elapsed_ms, delay, self.reduced)
	}

	pub(crate) fn edge_progress(&self, from: &str, to: &str) -> f32 {
		if !self.active() {
			return 1.;
		}
		let from_delay = self.delays.get(from).copied().unwrap_or(0);
		let to_delay = self.delays.get(to).copied().unwrap_or(0);
		line_reveal_progress(self.elapsed_ms, from_delay, to_delay, self.reduced)
	}
}

/// When the open Graph's picture was first drawn, and its clusters' delays from then. The Graph page
/// keeps it for each opening, so a copy of the picture drawn under another name, as the page that
/// leaves is, reads the same clock and shows the picture as it was left.
#[derive(Default)]
pub(crate) struct RevealClock {
	began: Option<Instant>,
	delays: Option<HashMap<String, u64>>,
	settled: bool,
}

impl RevealClock {
	/// Marks the opening reveal already settled so a warm background Graph never replays the sweep.
	pub(crate) fn settle(&mut self) {
		self.settled = true;
	}
}

/// The opening reveal of the Graph's picture at `now`, on the page's `clock`: the clock starts on
/// its first draw, and the delays are kept from the first draw with clusters.
pub(crate) fn constellation_reveal(clock: &RefCell<RevealClock>, sky: &Sky, now: Instant, window: &mut Window, cx: &App) -> ConstellationReveal {
	if clock.borrow().settled {
		return ConstellationReveal { delays: HashMap::new(), elapsed_ms: REVEAL_MS as f32, reduced: true };
	}
	let reduced = cx.reduce_motion();
	let (began, delays) = {
		let mut clock = clock.borrow_mut();
		let began = *clock.began.get_or_insert(now);
		if clock.delays.is_none() && !sky.clusters.is_empty() {
			clock.delays = Some(cluster_delays(sky));
		}
		(began, clock.delays.clone().unwrap_or_default())
	};
	let elapsed_ms = now.saturating_duration_since(began).as_secs_f32() * 1000.;
	if !reduced && elapsed_ms < REVEAL_MS as f32 {
		window.request_animation_frame();
	}
	ConstellationReveal { delays, elapsed_ms, reduced }
}

/// Which panel is currently open or leaving in the Graph slip.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum PanelKey {
	Topic(SharedString),
	Fact { fact_id: SharedString, topic_id: Option<SharedString> },
}

/// How the shown Graph panel entered.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PanelMotion {
	Still,
	Open,
	Swap,
}

#[derive(Clone)]
struct SlipState {
	current: Option<PanelKey>,
	closing: Option<PanelKey>,
	motion: PanelMotion,
	started: Option<Moment>,
	last_height: f32,
}

/// Computed vertical offset and stagger clock for the Graph detail slip.
#[derive(Clone)]
pub(crate) struct SlipFrame {
	pub(crate) shown: Option<PanelKey>,
	pub(crate) motion: PanelMotion,
	pub(crate) started: Option<Moment>,
	pub(crate) offset_y: Pixels,
	pub(crate) closing: bool,
}

/// Advances Graph slip travel state (vertical enter `220–320 ms` ease-out, exit `110–160 ms`
/// ease-in, instant at first render and under reduced motion).
pub(crate) fn slip_frame(target: Option<PanelKey>, est_height: f32, window: &mut Window, cx: &mut App) -> SlipFrame {
	let state = window.use_keyed_state("graph:slip-travel", cx, |_, _| SlipState {
		current: target.clone(),
		closing: None,
		motion: PanelMotion::Still,
		started: None,
		last_height: est_height.max(180.),
	});
	let mut st = state.read(cx).clone();
	let mut height_changed = false;
	if est_height > 40. && (est_height - st.last_height).abs() > 1. {
		st.last_height = est_height;
		height_changed = true;
	}
	if st.current != target {
		let prev = st.current.clone();
		st.current = target.clone();
		match (&prev, &target) {
			(None, Some(_)) => {
				st.closing = None;
				st.motion = PanelMotion::Open;
				st.started = Some(Moment::now(cx));
			}
			(Some(_), Some(_)) => {
				st.closing = None;
				st.motion = PanelMotion::Swap;
				st.started = Some(Moment::now(cx));
			}
			(Some(old), None) => {
				st.closing = Some(old.clone());
				st.motion = PanelMotion::Still;
				st.started = Some(Moment::now(cx));
			}
			(None, None) => {}
		}
		state.update(cx, |s, _| *s = st.clone());
	} else if height_changed {
		state.update(cx, |s, _| s.last_height = st.last_height);
	}

	if let Some(closing_key) = st.closing.clone() {
		let dur = slip_travel_ms(st.last_height, false);
		let t = st
			.started
			.map_or(1., |m| m.at(Move::ms(dur, Curve::EASE_IN), Duration::ZERO, Travel::Place, window, cx));
		if t >= 1. {
			state.update(cx, |s, _| {
				s.closing = None;
				s.started = None;
			});
			return SlipFrame { shown: None, motion: PanelMotion::Still, started: None, offset_y: px(0.), closing: false };
		}
		return SlipFrame {
			shown: Some(closing_key),
			motion: PanelMotion::Still,
			started: None,
			offset_y: px(st.last_height * t),
			closing: true,
		};
	}

	let Some(active_key) = st.current else {
		return SlipFrame { shown: None, motion: PanelMotion::Still, started: None, offset_y: px(0.), closing: false };
	};
	let offset_y = if st.motion == PanelMotion::Open
		&& let Some(started) = st.started
	{
		let dur = slip_travel_ms(st.last_height, true);
		let t = started.at(Move::ms(dur, Curve::EASE_OUT), Duration::ZERO, Travel::Place, window, cx);
		if t >= 1. && started.at(Move::NONE, Duration::from_millis(LAST_BY_MS), Travel::Place, window, cx) >= 1. {
			state.update(cx, |s, _| {
				s.motion = PanelMotion::Still;
				s.started = None;
			});
		}
		px(st.last_height * (1. - t))
	} else {
		if st.motion == PanelMotion::Swap
			&& let Some(started) = st.started
			&& started.at(Move::NONE, Duration::from_millis(LAST_BY_MS), Travel::Place, window, cx) >= 1.
		{
			state.update(cx, |s, _| {
				s.motion = PanelMotion::Still;
				s.started = None;
			});
		}
		px(0.)
	};
	SlipFrame { shown: Some(active_key), motion: st.motion, started: st.started, offset_y, closing: false }
}

/// Opacity (`0` or `1`) for a staggered link chip or topic moon inside an opening/swapped Graph slip.
pub(crate) fn step_chip_opacity(started: Option<Moment>, motion: PanelMotion, index: usize, gap_ms: u64, window: &mut Window, cx: &App) -> f32 {
	if motion == PanelMotion::Still || cx.reduce_motion() {
		return 1.;
	}
	let Some(started) = started else {
		return 1.;
	};
	let delay = Duration::from_millis(step_delay_ms(index, gap_ms));
	if started.at(Move::NONE, delay, Travel::Tone, window, cx) >= 1. { 1. } else { 0. }
}

#[cfg(test)]
mod tests {
	use super::*;
	use crate::derive::graph_layout::{Cluster, Sky};
	use gs_core::study::progress::TopicStatus;

	fn cluster(id: &str, cx: f32) -> Cluster {
		Cluster {
			topic_id: id.to_owned(),
			name: id.to_owned(),
			column: 0,
			status: TopicStatus::Strong,
			rate: Some(0.9),
			muted: false,
			cx,
			cy: 100.,
			r: 30.,
			name_top: 140.,
			text_w: 40.,
			text: vec![id.to_owned()],
			stars: Vec::new(),
		}
	}

	fn sky_of(clusters: Vec<Cluster>, width: f32) -> Sky {
		Sky { blocks: Vec::new(), width, height: 200., s: 8., clusters, by_topic: HashMap::new(), star_to_cluster: HashMap::new() }
	}

	fn sample_sky() -> Sky {
		sky_of(vec![cluster("left", 50.), cluster("mid", 200.), cluster("right", 350.)], 400.)
	}

	/// The topics of a space with over 400 facts, spread across a picture 1264 points wide.
	#[cfg(target_os = "macos")]
	fn wide_sky() -> Sky {
		let topics = [
			"Sample spaces, events and the axioms of probability",
			"Counting arrangements with and without repetition",
			"Conditional probability and Bayes' rule",
			"Independence of events and of random variables",
			"Discrete random variables and their distributions",
			"Expectation, variance and linearity",
			"Binomial, geometric and Poisson distributions",
			"Continuous random variables and densities",
			"The normal distribution and standardizing",
			"Joint distributions and covariance",
			"Markov and Chebyshev inequalities",
			"The law of large numbers",
			"The central limit theorem",
			"Generating functions",
			"Recurrence relations and their closed forms",
			"Graphs, trees and their traversals",
		];
		let step = 1264. / topics.len() as f32;
		sky_of(topics.iter().enumerate().map(|(i, name)| cluster(name, step * (i as f32 + 0.5))).collect(), 1264.)
	}

	/// The page leaving is a new copy of the Graph, drawn under another name (`travel-out`). Opened
	/// two seconds ago, its picture is whole, so the copy draws every cluster, name and line inked.
	#[cfg(target_os = "macos")]
	#[test]
	fn a_new_copy_of_a_graph_opened_two_seconds_ago_draws_every_cluster_fully_inked() {
		use std::rc::Rc;

		use gpui_kit::test::TestWindowExt as _;
		use gpui_kit::{AppContext as _, Context, IntoElement, Render, div, size};

		struct Probe {
			copy: Rc<RefCell<&'static str>>,
			seen: Rc<RefCell<Option<ConstellationReveal>>>,
			sky: Rc<Sky>,
			clock: RefCell<RevealClock>,
		}
		impl Render for Probe {
			fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
				let now = cx.background_executor().now();
				let copy = *self.copy.borrow();
				let reveal = window.with_element_namespace(copy, |window| constellation_reveal(&self.clock, &self.sky, now, window, cx));
				*self.seen.borrow_mut() = Some(reveal);
				div()
			}
		}
		let sky = Rc::new(wide_sky());
		let copy = Rc::new(RefCell::new("travel-in"));
		let seen = Rc::new(RefCell::new(None));
		let mut cx = crate::headless::context();
		let probe = Probe { copy: copy.clone(), seen: seen.clone(), sky: sky.clone(), clock: RefCell::default() };
		let (window, _) = crate::headless::open(&mut cx, size(px(1264.), px(800.)), |_, cx| cx.new(|_| probe));
		cx.update_window(window, |_, window, cx| window.render_frame(cx)).unwrap();
		cx.background_executor.advance_clock(Duration::from_secs(2));
		cx.update_window(window, |_, window, cx| window.render_frame(cx)).unwrap();
		*copy.borrow_mut() = "travel-out";
		cx.update_window(window, |_, window, cx| window.render_frame(cx)).unwrap();
		let reveal = seen.borrow_mut().take().unwrap();
		let pale: Vec<String> = sky
			.clusters
			.iter()
			.filter(|k| reveal.cluster_alpha(&k.topic_id) < 1. || reveal.name_alpha(&k.topic_id) < 1.)
			.map(|k| format!("{} at {:.2}", k.topic_id, reveal.cluster_alpha(&k.topic_id)))
			.collect();
		assert!(pale.is_empty(), "a copy of a Graph opened 2 s ago inks its clusters in again: {}", pale.join(", "));
		let first = &sky.clusters[0].topic_id;
		let last = &sky.clusters[sky.clusters.len() - 1].topic_id;
		assert_eq!(reveal.edge_progress(first, last), 1., "a copy of a Graph opened 2 s ago draws its lines again");
	}

	#[test]
	fn constellation_reveal_sweeps_left_to_right_and_edges_follow_both_endpoints() {
		let delays = cluster_delays(&sample_sky());
		assert_eq!(delays["left"], 0);
		assert_eq!(delays["mid"], 210);
		assert_eq!(delays["right"], REVEAL_SWEEP_MS);
		assert_eq!(cluster_reveal_alpha(0., 210, false), 0.);
		assert!(cluster_reveal_alpha(320., 210, false) > 0.5);
		assert_eq!(cluster_reveal_alpha(430., 210, false), 1.);
		// Edge between left (0) and right (420) starts at 420 + 200 = 620 and finishes at 840 < REVEAL_MS (880).
		assert_eq!(line_delay_ms(delays["left"], delays["right"]), 620);
		assert_eq!(line_reveal_progress(600., 0, 420, false), 0.);
		assert!(line_reveal_progress(730., 0, 420, false) > 0.5);
		assert_eq!(line_reveal_progress(REVEAL_MS as f32, 0, 420, false), 1.);
		// Reduced motion completes everything immediately.
		assert_eq!(cluster_reveal_alpha(0., 420, true), 1.);
		assert_eq!(line_reveal_progress(0., 0, 420, true), 1.);
	}

	#[test]
	fn slip_travel_and_stagger_timings_match_v0_6_83_bounds() {
		assert_eq!(slip_travel_ms(160., true), 220);
		assert_eq!(slip_travel_ms(400., true), 320);
		assert_eq!(slip_travel_ms(160., false), 110);
		assert_eq!(slip_travel_ms(400., false), 160);
		assert_eq!(step_delay_ms(0, CHIP_GAP_MS), 0);
		assert_eq!(step_delay_ms(3, CHIP_GAP_MS), 60);
		assert_eq!(step_delay_ms(20, CHIP_GAP_MS), LAST_BY_MS);
		assert_eq!(step_delay_ms(4, MOON_GAP_MS), 60);
	}
}
