//! Directional 420 ms Page Travel (`.lh-travel`).
//! Pages at depth 0 sit side by side in top-bar order (chats in no space, open spaces with their
//! chats, the "+" page, Settings); deeper sheets (Graph and Deadline at depth 1; Mock at depth 2)
//! slide vertically with the outgoing page leaving by `TRAVEL_GAP`, leaving the window background
//! untouched.

use std::rc::Rc;
use std::time::Duration;

use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, SharedString, Size, Pixels, TestSupportExt as _, Window, container_query, div, px};

use super::moment::Moment;
use super::Travel;
use crate::look::ActiveLook as _;
use crate::look::compose::Room;
use crate::look::moves::{Curve, Move};
use crate::pages::{Place, SpacePage};
use crate::records::spaces::Space;

/// The one large page-change move: 420 ms ease-out (`--lh-dur-page`, `--lh-ease-out`).
pub(crate) const PAGE_TRAVEL: Move = Move::ms(420, Curve::Bezier(0.2, 0., 0., 1.));
/// Maximum directional nudge for `solo_arrive` so incoming covers the viewport from frame 0.
const SOLO_ARRIVE_OFFSET: f32 = 24.;
/// Starting opacity for `solo_arrive` (never fades from blank black).
const SOLO_ARRIVE_MIN_OPACITY: f32 = 0.85;
/// Bare window-background gap between two pages sliding horizontally or vertically.
pub(crate) const TRAVEL_GAP: f32 = 40.;
/// Vertical lift/settle distance for stepping between a space overview and a chat inside it.
const STEP_OFFSET: f32 = 18.;
/// The page a step leaves fades evenly, so it is faint within a few frames and gone in 90 ms, at
/// just under a tenth a frame at 120 a second.
pub(super) const STEP_LEAVE: Move = Move::ms(90, Curve::Linear);
/// Scale-back curve when floating panels recede to reveal the shared sky (`280 ms` CSS ease).
const SKY_SCALE: Move = Move::ms(280, Curve::EASE);
/// Opacity fade curve when floating panels reveal or cover the shared sky (`260 ms` CSS ease;
/// `100 ms` linear dissolve under Reduce Motion via `Travel::Tone`).
const SKY_FADE: Move = Move::ms(260, Curve::EASE);
/// Target scale of receding foreground panels (`1.00 -> 0.97` on reveal, `0.97 -> 1.00` on cover).
const SKY_RECEDE_SCALE: f32 = 0.97;
/// Stride separating top-bar columns so sub-tabs within a space sit between adjacent spaces.
const SPACE_STRIDE: usize = 16;

/// Frozen renderer closure capturing a page's snapshot model for the travel window.
/// `outgoing` is true when painting the inert leaving snapshot behind/beside the live page.
pub(crate) type PageRenderer = Rc<dyn Fn(Room, bool, &mut Window, &mut App) -> AnyElement>;

/// Which way the window travels from one page to the next.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TravelWay {
	/// Target lies to the left: outgoing exits right, incoming enters from left.
	Left,
	/// Target lies to the right: outgoing exits left, incoming enters from right.
	Right,
	/// Target is a deeper sheet: outgoing exits upward, incoming enters from below.
	Up,
	/// Target is shallower: outgoing exits downward, incoming enters from above.
	Down,
	/// Stepping from a space overview into a chat inside that same space: gentle lift + cross-fade.
	StepIn,
	/// Stepping from a chat back out to its space overview: gentle settle + cross-fade.
	StepOut,
	/// Entering Graph: floating panels scale gently back (1.0 -> 0.97) and fade out as Graph rises underneath.
	RevealSky,
	/// Leaving Graph: floating panels scale gently forward (0.97 -> 1.0) and fade in as Graph fades out underneath.
	CoverSky,
}

/// Where a page sits in the window's sheet stack: its identity key, sheet depth, left-to-right
/// column, whether it is a chat inside that column, and whether it is the Graph view.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct TravelCoord {
	pub(crate) key: SharedString,
	pub(crate) depth: u8,
	pub(crate) column: usize,
	pub(crate) in_chat: bool,
	pub(crate) is_graph: bool,
}

/// Active directional travel holding the frozen outgoing page until the 420 ms slide completes.
pub(crate) struct PageTravel {
	outgoing: Option<PageRenderer>,
	way: TravelWay,
	began: Moment,
}

/// Whether `a` and `b` share a singleton page entity so they use `solo_arrive` instead of painting
/// both layers simultaneously in one GPUI frame. A space overview and a space chat both read the
/// singleton `ProgressPage`, so cross-space jumps keep `solo_arrive` (since `arrive()` already
/// switched `ProgressPage` to the destination space). Stepping within the same space (`StepIn` /
/// `StepOut`) keeps `ProgressPage` on the same space and can cross-fade both layers unless a
/// right-side file (`FilesPage` / `file_body_scroll`) is visible on both.
fn shares_page_entity(a: &Place, b: &Place, way: TravelWay, right_file_open: bool) -> bool {
	if matches!(
		(a, b),
		(Place::Space { page: SpacePage::Progress, .. }, Place::SavedLesson(_))
			| (Place::SavedLesson(_), Place::Space { page: SpacePage::Progress, .. })
	) {
		return !matches!(way, TravelWay::StepIn | TravelWay::StepOut) || right_file_open;
	}
	matches!(
		(a, b),
		(Place::Settings, Place::Settings)
			| (Place::SavedLesson(_), Place::SavedLesson(_))
			| (Place::Deadline(_), Place::Deadline(_))
			| (Place::Mock { .. }, Place::Mock { .. })
			| (Place::Plugin { .. }, Place::Plugin { .. })
			| (Place::Graph, Place::Graph)
			| (Place::Space { page: SpacePage::Graph, .. }, Place::Graph)
			| (Place::Graph, Place::Space { page: SpacePage::Graph, .. })
			| (Place::Gone(_), Place::Gone(_))
	) || matches!(
		(a, b),
		(Place::Space { page: p1, .. }, Place::Space { page: p2, .. }) if p1 == p2
	)
}

/// Holds the window's active `Place`, the frozen snapshot renderer of the most recently drawn
/// page, and any in-flight 420 ms directional `PageTravel`.
pub(crate) struct PlaceSlot {
	shown: Place,
	travel: Option<PageTravel>,
	last: Option<(Place, PageRenderer)>,
}

impl PlaceSlot {
	pub(crate) fn new(shown: Place) -> PlaceSlot {
		PlaceSlot { shown, travel: None, last: None }
	}

	pub(crate) fn shown(&self) -> &Place {
		&self.shown
	}

	/// Jumps straight to `place` with no travel animation (used by `open_at` and tests).
	pub(crate) fn set_instant(&mut self, place: Place) {
		self.shown = place;
		self.travel = None;
		self.last = None;
	}

	/// Transitions to `next`, starting a directional travel from the last rendered page snapshot
	/// whenever the coordinate changes and reduced motion is off.
	pub(crate) fn travel_to(
		&mut self,
		next: Place,
		open_spaces: &[Space],
		from_space: Option<&str>,
		to_space: Option<&str>,
		right_file_open: bool,
		cx: &App,
	) {
		let from = place_coord(&self.shown, open_spaces, from_space);
		let to = place_coord(&next, open_spaces, to_space);
		// From one space's page to another's the page holds still and only its words slide.
		let space_pages = [&self.shown, &next].iter().all(|place| matches!(place, Place::Space { page: SpacePage::Progress, .. }));
		let way = way_between(&from, &to).filter(|_| !space_pages);
		let prev = std::mem::replace(&mut self.shown, next);
		self.travel = way.and_then(|way| {
			let outgoing = if shares_page_entity(&prev, &self.shown, way, right_file_open) {
				None
			} else {
				let (saved_place, renderer) = self.last.as_ref()?;
				if *saved_place != prev {
					return None;
				}
				Some(renderer.clone())
			};
			PageTravel::start(outgoing, way, cx)
		});
	}

	/// Remembers the frozen renderer for the current page so the next navigation can slide it out.
	pub(crate) fn remember(&mut self, place: Place, renderer: PageRenderer) {
		self.last = Some((place, renderer));
	}

	/// Draws the current page, animating simultaneously with any frozen outgoing page while in flight.
	pub(crate) fn draw(&mut self, incoming: PageRenderer, window: &mut Window, cx: &App) -> AnyElement {
		PageTravel::render(&mut self.travel, incoming, window, cx)
	}
}

impl PageTravel {
	/// Starts a directional travel from `outgoing` unless reduced motion is enabled (`RevealSky`
	/// and `CoverSky` still run a 100 ms linear dissolve with zero scale under reduced motion).
	pub(crate) fn start(outgoing: Option<PageRenderer>, way: TravelWay, cx: &App) -> Option<PageTravel> {
		if cx.reduce_motion() && !matches!(way, TravelWay::RevealSky | TravelWay::CoverSky) {
			return None;
		}
		Some(PageTravel { outgoing, way, began: Moment::now(cx) })
	}

	/// Renders either the live incoming page alone (at rest or once travel finishes) or both the
	/// frozen outgoing page and the live incoming page animating simultaneously until settled.
	pub(crate) fn render(
		active: &mut Option<PageTravel>,
		incoming: PageRenderer,
		window: &mut Window,
		cx: &App,
	) -> AnyElement {
		let state = active.as_ref().and_then(|travel| {
			let sky = matches!(travel.way, TravelWay::RevealSky | TravelWay::CoverSky);
			let step = matches!(travel.way, TravelWay::StepIn | TravelWay::StepOut);
			let (progress, kept) = if sky {
				let place_t = travel.began.at(SKY_SCALE, Duration::ZERO, Travel::Place, window, cx);
				let tone_t = travel.began.at(SKY_FADE, Duration::ZERO, Travel::Tone, window, cx);
				let done = place_t >= 1. && tone_t >= 1.;
				if done {
					return None;
				}
				(place_t, tone_t)
			} else if step {
				let progress = travel.began.zen(window, cx);
				if progress >= 1. {
					return None;
				}
				let kept = 1. - travel.began.at(STEP_LEAVE, Duration::ZERO, Travel::Tone, window, cx);
				(progress, kept)
			} else {
				let page_enter = cx.look().moves.page.enter;
				let mv = if travel.outgoing.is_some() { Move { length: PAGE_TRAVEL.length, curve: page_enter.curve } } else { page_enter };
				let progress = travel.began.at(mv, Duration::ZERO, Travel::Place, window, cx);
				if progress >= 1. {
					return None;
				}
				(progress, 1.)
			};
			Some((travel.way, progress, kept, travel.outgoing.clone()))
		});
		if state.is_none() {
			*active = None;
		}
		// One `container_query` closure type for both active travel and rest so GPUI keeps every
		// keyed element state inside `incoming` alive across `progress >= 1.0` without remounting.
		container_query(move |size, window, cx| match &state {
			Some((way, progress, kept, outgoing)) => compose_travel(size, *way, (*progress, *kept), outgoing.clone(), incoming.clone(), window, cx),
			None => at_rest(size, incoming.clone(), window, cx),
		})
		.into_any_element()
	}
}

fn space_tab_offset(page: SpacePage) -> usize {
	match page {
		SpacePage::Progress => 0,
		SpacePage::Graph => 1,
	}
}

/// Depth of `place` in the sheet stack (0 for top-bar workspaces, in-workspace chats, and Graph
/// which reveals the anchored sky in place; 1 for Deadline; 2 for Mock).
pub(crate) fn place_depth(place: &Place) -> u8 {
	match place {
		Place::Mock { .. } => 2,
		Place::Deadline(_) => 1,
		_ => 0,
	}
}

/// Coordinate `(key, depth, column)` of `place` given the open spaces in top-bar order and the
/// active space id (used to place deeper sheets in their owning space's column).
pub(crate) fn place_coord(place: &Place, open_spaces: &[Space], active_space: Option<&str>) -> TravelCoord {
	let depth = place_depth(place);
	let space_col = |id: &str| {
		open_spaces
			.iter()
			.position(|s| s.id.as_ref() == id)
			.map_or((2 + open_spaces.len()) * SPACE_STRIDE, |at| (2 + at) * SPACE_STRIDE)
	};
	match place {
		// The "+" page sits where its key does: after the spaces' tabs.
		Place::NewSpace => TravelCoord { key: "new-space".into(), depth, column: (2 + open_spaces.len()) * SPACE_STRIDE, in_chat: false, is_graph: false },
		Place::Space { id, page } => TravelCoord {
			key: format!("space:{id}:{}", page.name()).into(),
			depth,
			column: space_col(id.as_ref()) + space_tab_offset(*page),
			in_chat: false,
			is_graph: *page == SpacePage::Graph,
		},
		Place::Plugin { space, plugin } => TravelCoord {
			key: format!("plugin:{space}:{plugin}").into(),
			depth,
			column: space_col(space.as_ref()) + 4,
			in_chat: false,
			is_graph: false,
		},
		Place::Graph => TravelCoord {
			key: "graph".into(),
			depth,
			column: (2 + open_spaces.len()) * SPACE_STRIDE + space_tab_offset(SpacePage::Graph),
			in_chat: false,
			is_graph: true,
		},
		Place::Settings => TravelCoord { key: "settings".into(), depth, column: (3 + open_spaces.len()) * SPACE_STRIDE, in_chat: false, is_graph: false },
		Place::Deadline(id) => TravelCoord {
			key: format!("deadline:{id}").into(),
			depth,
			column: active_space.map_or((2 + open_spaces.len()) * SPACE_STRIDE, space_col),
			in_chat: false,
			is_graph: false,
		},
		Place::SavedLesson(id) => TravelCoord {
			key: format!("lesson:{id}").into(),
			depth,
			column: active_space.map_or(0, space_col),
			in_chat: true,
			is_graph: false,
		},
		Place::Mock { space, mock } => TravelCoord {
			key: format!("mock:{space}:{mock}").into(),
			depth,
			column: space_col(space.as_ref()),
			in_chat: false,
			is_graph: false,
		},
		Place::Gone(path) => TravelCoord {
			key: format!("gone:{path}").into(),
			depth,
			column: (3 + open_spaces.len()) * SPACE_STRIDE,
			in_chat: false,
			is_graph: false,
		},
	}
}

/// Direction to travel from `from` to `to`: RevealSky / CoverSky when entering or leaving Graph,
/// sideways across top-bar columns, up/down across sheet depths, and `StepIn`/`StepOut` between a
/// space overview and a chat in the same column.
pub(crate) fn way_between(from: &TravelCoord, to: &TravelCoord) -> Option<TravelWay> {
	if from.key == to.key {
		return None;
	}
	if !from.is_graph && to.is_graph {
		return Some(TravelWay::RevealSky);
	}
	if from.is_graph && !to.is_graph {
		return Some(TravelWay::CoverSky);
	}
	if from.depth != to.depth {
		return Some(if to.depth > from.depth { TravelWay::Up } else { TravelWay::Down });
	}
	if from.column == to.column {
		if from.in_chat != to.in_chat {
			return Some(if to.in_chat { TravelWay::StepIn } else { TravelWay::StepOut });
		}
		return None;
	}
	Some(if to.column < from.column { TravelWay::Left } else { TravelWay::Right })
}

/// Keeps the incoming page under one stable `ElementId` (`"travel-in"`) both during and after
/// travel so keyed `RenderOnce` states (keys, spinners, meters) do not reset at `progress >= 1.0`.
fn at_rest(size: Size<Pixels>, incoming: PageRenderer, window: &mut Window, cx: &mut App) -> AnyElement {
	let in_el = incoming(Room::of(size), false, window, cx);
	div().relative().size_full().overflow_hidden().child(div().id("travel-in").size_full().child(in_el).test_support()).into_any_element()
}

/// Subtle directional arrive `(dx, dy, opacity)` when `outgoing` is `None`. Keeps `incoming`
/// visible and within `<= 24 px` of origin from frame 0 (`opacity >= 0.85`), eliminating blank
/// black frames when switching between tabs that share one singleton page entity.
fn solo_arrive(way: TravelWay, progress: f32) -> (f32, f32, f32) {
	let t = progress.clamp(0., 1.);
	let rem = 1. - t;
	let opacity = SOLO_ARRIVE_MIN_OPACITY + (1. - SOLO_ARRIVE_MIN_OPACITY) * t;
	match way {
		TravelWay::Right => (SOLO_ARRIVE_OFFSET * rem, 0., opacity),
		TravelWay::Left => (-SOLO_ARRIVE_OFFSET * rem, 0., opacity),
		TravelWay::Up => (0., SOLO_ARRIVE_OFFSET * rem, opacity),
		TravelWay::Down => (0., -16. * rem, opacity),
		TravelWay::StepIn => (0., STEP_OFFSET * rem, opacity),
		TravelWay::StepOut => (0., -STEP_OFFSET * rem, opacity),
		TravelWay::RevealSky | TravelWay::CoverSky => (0., 0., opacity),
	}
}

/// The travel `way` at `(progress, kept)`. For `RevealSky`/`CoverSky`, `progress` is the scale
/// curve (`Travel::Place`) and `kept` is the opacity curve (`Travel::Tone`).
fn compose_travel(
	size: Size<Pixels>,
	way: TravelWay,
	(progress, kept): (f32, f32),
	outgoing: Option<PageRenderer>,
	incoming: PageRenderer,
	window: &mut Window,
	cx: &mut App,
) -> AnyElement {
	let room = Room::of(size);
	let host = div().relative().size_full().overflow_hidden();
	if matches!(way, TravelWay::RevealSky | TravelWay::CoverSky) {
		return compose_sky_reveal(host, (size, room), way, (progress, kept), (outgoing, incoming), window, cx);
	}
	let (w, h) = (f32::from(size.width), f32::from(size.height));
	let solo = outgoing.is_none();
	let out_el = outgoing.filter(|_| kept > 0.).map(|render| {
		let el = window.with_element_namespace("travel-out", |window| render(room, true, window, cx));
		super::inert(div().size_full().child(el)).into_any_element()
	});
	let in_el = incoming(room, false, window, cx);
	if solo {
		let (dx, dy, opacity) = solo_arrive(way, progress);
		return host
			.child(
				div()
					.id("travel-in")
					.absolute()
					.left(px(dx))
					.top(px(dy))
					.w(size.width)
					.h(size.height)
					.opacity(opacity)
					.child(in_el)
					.test_support(),
			)
			.into_any_element();
	}
	match way {
		TravelWay::Right => {
			let span = w + TRAVEL_GAP;
			host
				.child(div().absolute().top_0().left(px(-span * progress)).w(size.width).h(size.height).children(out_el))
				.child(div().id("travel-in").absolute().top_0().left(px(span * (1. - progress))).w(size.width).h(size.height).child(in_el).test_support())
				.into_any_element()
		}
		TravelWay::Left => {
			let span = w + TRAVEL_GAP;
			host
				.child(div().absolute().top_0().left(px(span * progress)).w(size.width).h(size.height).children(out_el))
				.child(div().id("travel-in").absolute().top_0().left(px(-span * (1. - progress))).w(size.width).h(size.height).child(in_el).test_support())
				.into_any_element()
		}
		TravelWay::Up => {
			let span = h + TRAVEL_GAP;
			host
				.child(div().absolute().left_0().top(px(-span * progress)).w(size.width).h(size.height).children(out_el))
				.child(div().id("travel-in").absolute().left_0().top(px(span * (1. - progress))).w(size.width).h(size.height).child(in_el).test_support())
				.into_any_element()
		}
		TravelWay::Down => {
			let span = h + TRAVEL_GAP;
			host
				.child(div().absolute().left_0().top(px(span * progress)).w(size.width).h(size.height).children(out_el))
				.child(div().id("travel-in").absolute().left_0().top(px(-span * (1. - progress))).w(size.width).h(size.height).child(in_el).test_support())
				.into_any_element()
		}
		TravelWay::StepIn | TravelWay::StepOut => compose_step(host, size, way, (progress, kept), out_el, in_el),
		TravelWay::RevealSky | TravelWay::CoverSky => unreachable!(),
	}
}

/// Reveals or covers the Graph layer: floating foreground panels gently scale back
/// (`1.00 -> 0.97`) and fade out entering Graph, and scale forward (`0.97 -> 1.00`) and fade in
/// leaving Graph. Under Reduce Motion scale stays `1.0` with a crisp `100 ms` linear dissolve.
fn compose_sky_reveal(
	host: gpui_kit::Div,
	(size, room): (Size<Pixels>, Room),
	way: TravelWay,
	(place_t, tone_t): (f32, f32),
	(outgoing, incoming): (Option<PageRenderer>, PageRenderer),
	window: &mut Window,
	cx: &mut App,
) -> AnyElement {
	let reduced = cx.reduce_motion();
	match way {
		TravelWay::RevealSky => {
			let opacity = (1. - tone_t).clamp(0., 1.);
			let scale = if reduced { 1. } else { 1. - (1. - SKY_RECEDE_SCALE) * place_t.clamp(0., 1.) };
			let out_el = (opacity > 0.005).then_some(outgoing).flatten().map(|render| {
				let el = window.with_element_namespace("travel-out", |window| render(room, true, window, cx));
				let panel = super::inert(div().size_full().child(div().id("travel-out").size_full().opacity(opacity).child(el).test_support()));
				div()
					.absolute()
					.inset_0()
					.child(if (scale - 1.).abs() > 1e-4 { crate::kit::glass::scaled_centered(panel, scale).into_any_element() } else { panel.into_any_element() })
			});
			host.children(out_el).into_any_element()
		}
		TravelWay::CoverSky => {
			let opacity = tone_t.clamp(0., 1.);
			let scale = if reduced { 1. } else { SKY_RECEDE_SCALE + (1. - SKY_RECEDE_SCALE) * place_t.clamp(0., 1.) };
			let in_el = incoming(room, false, window, cx);
			let panel = div().id("travel-in").w(size.width).h(size.height).opacity(opacity).child(in_el).test_support();
			host
				.child(
					div()
						.absolute()
						.inset_0()
						.child(if (scale - 1.).abs() > 1e-4 { crate::kit::glass::scaled_centered(panel, scale).into_any_element() } else { panel.into_any_element() }),
				)
				.into_any_element()
		}
		_ => unreachable!(),
	}
}

/// A step between a space's overview and a chat in it: the page that comes drifts `STEP_OFFSET`
/// into place on the Zen spring as it fades in, while the page left drifts the other way and fades
/// faster (`kept`), so the two never read as one double picture.
fn compose_step(
	host: gpui_kit::Div,
	size: Size<Pixels>,
	way: TravelWay,
	(progress, kept): (f32, f32),
	out_el: Option<AnyElement>,
	in_el: AnyElement,
) -> AnyElement {
	let t = progress.clamp(0., 1.);
	let dir = if way == TravelWay::StepIn { 1. } else { -1. };
	let in_opacity = 1. - (1. - t).powi(2);
	let layer = |id: &'static str, dy: f32, opacity: f32, child: AnyElement| {
		div().id(id).absolute().left_0().top(px(dy)).w(size.width).h(size.height).opacity(opacity).child(child).test_support()
	};
	host
		.children(out_el.map(|out_el| layer("travel-out", -STEP_OFFSET * dir * t, kept.clamp(0., 1.), out_el)))
		.child(layer("travel-in", STEP_OFFSET * dir * (1. - t), in_opacity, in_el))
		.into_any_element()
}

#[cfg(test)]
mod tests {
	use gpui_kit::TestAppContext;

	use super::*;

	fn sample_spaces() -> Vec<Space> {
		vec![
			Space { id: "spc_a".into(), name: "Linear".into(), color_index: 0, tint: None, closed: false, found: Vec::new(), file_count: 0, linked_folder: None, fits: None, unnamed: false },
			Space { id: "spc_b".into(), name: "Physics".into(), color_index: 2, tint: None, closed: false, found: Vec::new(), file_count: 0, linked_folder: None, fits: None, unnamed: false },
		]
	}

	#[test]
	fn horizontal_and_vertical_travel_directions_follow_top_bar_order_and_depth() {
		let spaces = sample_spaces();
		let coord = |p: &Place, active: Option<&str>| place_coord(p, &spaces, active);

		let new_space = coord(&Place::NewSpace, None);
		let spc_a_prog = coord(&Place::Space { id: "spc_a".into(), page: SpacePage::Progress }, Some("spc_a"));
		let spc_b_prog = coord(&Place::Space { id: "spc_b".into(), page: SpacePage::Progress }, Some("spc_b"));
		let settings = coord(&Place::Settings, None);
		let graph = coord(&Place::Space { id: "spc_a".into(), page: SpacePage::Graph }, Some("spc_a"));
		let deadline = coord(&Place::Deadline("dl_1".into()), Some("spc_a"));
		let loose_chat_1 = coord(&Place::SavedLesson("talk_1".into()), None);
		let loose_chat_2 = coord(&Place::SavedLesson("talk_2".into()), None);
		let lesson_a1 = coord(&Place::SavedLesson("chat_a1".into()), Some("spc_a"));
		let lesson_a2 = coord(&Place::SavedLesson("chat_a2".into()), Some("spc_a"));
		let lesson_b = coord(&Place::SavedLesson("chat_b".into()), Some("spc_b"));
		let mock = coord(&Place::Mock { space: "spc_a".into(), mock: "mock_1".into() }, Some("spc_a"));

		assert_eq!(lesson_a1.depth, 0);
		assert_eq!(loose_chat_1.depth, 0);
		assert_eq!(loose_chat_1.column, 0, "a chat in no space sits before every space");
		assert_eq!(lesson_a1.column, spc_a_prog.column);
		assert_eq!(mock.depth, 2);

		// Same-place and chat-to-chat transitions stay instant; space overview <-> chat steps in/out.
		assert_eq!(way_between(&new_space, &new_space), None);
		assert_eq!(way_between(&loose_chat_1, &loose_chat_2), None);
		assert_eq!(way_between(&spc_a_prog, &lesson_a1), Some(TravelWay::StepIn));
		assert_eq!(way_between(&lesson_a1, &spc_a_prog), Some(TravelWay::StepOut));
		assert_eq!(way_between(&lesson_a1, &lesson_a2), None);

		// Cross-workspace transitions slide horizontally in top-bar order.
		assert_eq!(way_between(&loose_chat_1, &spc_a_prog), Some(TravelWay::Right));
		assert_eq!(way_between(&spc_a_prog, &loose_chat_1), Some(TravelWay::Left));
		assert_eq!(way_between(&spc_b_prog, &new_space), Some(TravelWay::Right), "the \"+\" page is after the spaces, as its key is");
		assert_eq!(way_between(&new_space, &lesson_a1), Some(TravelWay::Left));
		assert_eq!(way_between(&lesson_a1, &lesson_b), Some(TravelWay::Right));
		assert_eq!(way_between(&lesson_b, &lesson_a1), Some(TravelWay::Left));
		assert_eq!(way_between(&spc_a_prog, &spc_b_prog), Some(TravelWay::Right));
		assert_eq!(way_between(&spc_b_prog, &settings), Some(TravelWay::Right));
		assert_eq!(way_between(&settings, &new_space), Some(TravelWay::Left));

		// Entering/leaving Graph reveals or covers the anchored sky in place; Deadline and Mock slide Up/Down.
		assert_eq!(way_between(&spc_a_prog, &graph), Some(TravelWay::RevealSky));
		assert_eq!(way_between(&lesson_a1, &graph), Some(TravelWay::RevealSky));
		assert_eq!(way_between(&graph, &spc_a_prog), Some(TravelWay::CoverSky));
		assert_eq!(way_between(&graph, &lesson_a1), Some(TravelWay::CoverSky));
		assert_eq!(way_between(&spc_a_prog, &deadline), Some(TravelWay::Up));
		assert_eq!(way_between(&lesson_a1, &deadline), Some(TravelWay::Up));
		assert_eq!(way_between(&deadline, &lesson_a1), Some(TravelWay::Down));
		assert_eq!(way_between(&deadline, &mock), Some(TravelWay::Up));
		assert_eq!(way_between(&lesson_a1, &mock), Some(TravelWay::Up));
		assert_eq!(way_between(&mock, &lesson_a1), Some(TravelWay::Down));
		assert_eq!(way_between(&deadline, &new_space), Some(TravelWay::Down));
		assert!(!shares_page_entity(&Place::NewSpace, &Place::SavedLesson("chat_a1".into()), TravelWay::Left, false));
		assert!(!shares_page_entity(&Place::Space { id: "spc_a".into(), page: SpacePage::Progress }, &Place::SavedLesson("chat_a1".into()), TravelWay::StepIn, false));
		assert!(shares_page_entity(&Place::Space { id: "spc_a".into(), page: SpacePage::Progress }, &Place::SavedLesson("chat_a1".into()), TravelWay::StepIn, true));
		assert!(shares_page_entity(&Place::Space { id: "spc_a".into(), page: SpacePage::Progress }, &Place::SavedLesson("chat_b1".into()), TravelWay::Right, false));
		assert!(shares_page_entity(&Place::SavedLesson("chat_a1".into()), &Place::SavedLesson("chat_a2".into()), TravelWay::Right, false));
	}

	#[test]
	fn solo_arrive_never_starts_off_screen_or_blank_black() {
		for way in [TravelWay::Left, TravelWay::Right, TravelWay::Up, TravelWay::Down, TravelWay::StepIn, TravelWay::StepOut] {
			let (dx0, dy0, op0) = solo_arrive(way, 0.0);
			assert!(dx0.abs() <= 32. && dy0.abs() <= 32., "{way:?} frame 0 shifted too far: ({dx0}, {dy0})");
			assert!(op0 >= 0.8, "{way:?} frame 0 opacity too low: {op0}");
			let (dx1, dy1, op1) = solo_arrive(way, 1.0);
			assert!(dx1.abs() < 0.01 && dy1.abs() < 0.01 && (op1 - 1.0).abs() < 0.01, "{way:?} did not settle at origin: ({dx1}, {dy1}, {op1})");
		}
	}

	#[gpui_kit::test]
	fn reduced_motion_skips_page_travel_immediately(cx: &mut TestAppContext) {
		let dummy: PageRenderer = Rc::new(|_, _, _, _| div().into_any_element());
		cx.update(|cx| {
			cx.set_reduce_motion(true);
			assert!(PageTravel::start(Some(dummy.clone()), TravelWay::Right, cx).is_none());
			cx.set_reduce_motion(false);
			assert!(PageTravel::start(Some(dummy), TravelWay::Right, cx).is_some());
		});
	}
}
