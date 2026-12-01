//! Directional 420 ms Page Travel (`.lh-travel`), ported from `travel-model.ts`.
//! Pages at depth 0 sit side by side in top-bar order (Home, Ask, open spaces with their sub-tabs,
//! `+` / no-space, Settings); deeper sheets (Study, Deadline at depth 1; Lesson, Mock, CheatSheet
//! at depth 2) slide up over the stationary lower page and back down when leaving.

use std::rc::Rc;
use std::time::Duration;

use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, SharedString, Size, Pixels, Window, container_query, div, px};

use super::moment::Moment;
use super::Travel;
use crate::kit::pixel;
use crate::look::ActiveLook as _;
use crate::look::compose::Room;
use crate::look::moves::{Curve, Move};
use crate::pages::{Place, SpacePage};
use crate::records::spaces::Space;

/// The one large page-change move: 420 ms ease-out (`--lh-dur-page`, `--lh-ease-out`).
pub(crate) const PAGE_TRAVEL: Move = Move::ms(420, Curve::Bezier(0.2, 0., 0., 1.));
/// Bare dotted-ground gap between two pages sliding horizontally side by side.
pub(crate) const TRAVEL_GAP: f32 = 40.;
/// Stride separating top-bar columns so sub-tabs within a space sit between adjacent spaces.
const SPACE_STRIDE: usize = 16;

/// Frozen renderer closure capturing a page's snapshot model for the 420 ms travel window.
pub(crate) type PageRenderer = Rc<dyn Fn(Room, &mut Window, &mut App) -> AnyElement>;

/// Which way the window travels from one page to the next.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TravelWay {
	/// Target lies to the left: outgoing exits right, incoming enters from left.
	Left,
	/// Target lies to the right: outgoing exits left, incoming enters from right.
	Right,
	/// Target is a deeper sheet: incoming slides up from the bottom over the stationary lower page.
	Up,
	/// Target is shallower: outgoing deeper sheet slides down uncovering the stationary lower page.
	Down,
}

/// Where a page sits in the window's sheet stack: its identity key, sheet depth, and left-to-right column.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct TravelCoord {
	pub(crate) key: SharedString,
	pub(crate) depth: u8,
	pub(crate) column: usize,
}

/// Active directional travel holding the frozen outgoing page until the 420 ms slide completes.
pub(crate) struct PageTravel {
	outgoing: Option<PageRenderer>,
	outgoing_is_lesson: bool,
	way: TravelWay,
	began: Moment,
}

/// Whether two `Place`s share a singleton page entity/scroll handle in `Frame` (so both cannot be
/// painted simultaneously in the same GPUI frame without colliding on inline elements).
fn shares_page_entity(a: &Place, b: &Place) -> bool {
	matches!(
		(a, b),
		(Place::Home, Place::Home)
			| (Place::Study, Place::Study)
			| (Place::Ask(_), Place::Ask(_))
			| (Place::Settings, Place::Settings)
			| (Place::SavedLesson(_), Place::SavedLesson(_))
			| (Place::Deadline(_), Place::Deadline(_))
			| (Place::CheatSheet(_), Place::CheatSheet(_))
			| (Place::Mock { .. }, Place::Mock { .. })
			| (Place::Plugin { .. }, Place::Plugin { .. })
			| (Place::Gone(_), Place::Gone(_))
	) || matches!(
		(a, b),
		(Place::Space { page: p1, .. } | Place::NoSpace(p1), Place::Space { page: p2, .. } | Place::NoSpace(p2)) if p1 == p2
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

	/// Transitions to `next`, starting a 420 ms directional travel from the last rendered page
	/// snapshot whenever the coordinate changes and reduced motion is off.
	pub(crate) fn travel_to(
		&mut self,
		next: Place,
		open_spaces: &[Space],
		from_space: Option<&str>,
		to_space: Option<&str>,
		cx: &App,
	) {
		let from = place_coord(&self.shown, open_spaces, from_space);
		let to = place_coord(&next, open_spaces, to_space);
		let way = way_between(&from, &to);
		let prev = std::mem::replace(&mut self.shown, next);
		self.travel = way.and_then(|way| {
			let outgoing = if shares_page_entity(&prev, &self.shown) {
				None
			} else {
				let (saved_place, renderer) = self.last.as_ref()?;
				if *saved_place != prev {
					return None;
				}
				Some(renderer.clone())
			};
			PageTravel::start(outgoing, matches!(prev, Place::SavedLesson(_)), way, cx)
		});
	}

	/// Remembers the frozen renderer for the current page so the next navigation can slide it out.
	pub(crate) fn remember(&mut self, place: Place, renderer: PageRenderer) {
		self.last = Some((place, renderer));
	}

	/// Draws the current page, sliding simultaneously with any frozen outgoing page for 420 ms.
	pub(crate) fn draw(&mut self, incoming: PageRenderer, window: &mut Window, cx: &App) -> AnyElement {
		let is_lesson = matches!(self.shown, Place::SavedLesson(_));
		PageTravel::render(&mut self.travel, incoming, is_lesson, window, cx)
	}
}

impl PageTravel {
	/// Starts a directional travel from `outgoing` unless reduced motion is enabled.
	pub(crate) fn start(outgoing: Option<PageRenderer>, outgoing_is_lesson: bool, way: TravelWay, cx: &App) -> Option<PageTravel> {
		if cx.reduce_motion() {
			return None;
		}
		Some(PageTravel { outgoing, outgoing_is_lesson, way, began: Moment::now(cx) })
	}

	/// Renders either the live incoming page alone (at rest or once travel finishes) or both the
	/// frozen outgoing page and the live incoming page sliding simultaneously for 420 ms.
	pub(crate) fn render(
		active: &mut Option<PageTravel>,
		incoming: PageRenderer,
		incoming_is_lesson: bool,
		window: &mut Window,
		cx: &App,
	) -> AnyElement {
		let Some(travel) = active.as_ref() else {
			return container_query(move |size, window, cx| incoming(Room::of(size), window, cx)).into_any_element();
		};
		let curve = cx.look().moves.page.enter.curve;
		let mv = Move { length: PAGE_TRAVEL.length, curve };
		let progress = travel.began.at(mv, Duration::ZERO, Travel::Place, window, cx);
		if progress >= 1. {
			*active = None;
			return container_query(move |size, window, cx| incoming(Room::of(size), window, cx)).into_any_element();
		}
		let outgoing = travel.outgoing.clone();
		let outgoing_is_lesson = travel.outgoing_is_lesson;
		let way = travel.way;
		container_query(move |size, window, cx| {
			compose_travel(size, way, progress, (outgoing.clone(), outgoing_is_lesson), (incoming.clone(), incoming_is_lesson), window, cx)
		})
		.into_any_element()
	}
}

fn space_tab_offset(page: SpacePage) -> usize {
	match page {
		SpacePage::Progress => 0,
		SpacePage::Files => 1,
		SpacePage::Deadlines => 2,
		SpacePage::Graph => 3,
	}
}

/// Depth of `place` in the sheet stack (0 for top-bar pages, 1 for Deadline/Study, 2 for Lesson/Mock/CheatSheet).
pub(crate) fn place_depth(place: &Place) -> u8 {
	match place {
		Place::SavedLesson(_) | Place::Mock { .. } | Place::CheatSheet(_) => 2,
		Place::Study | Place::Deadline(_) => 1,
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
		Place::Home => TravelCoord { key: "home".into(), depth, column: 0 },
		Place::Ask(_) => TravelCoord { key: "ask".into(), depth, column: SPACE_STRIDE },
		Place::Space { id, page } => TravelCoord {
			key: format!("space:{id}:{}", page.name()).into(),
			depth,
			column: space_col(id.as_ref()) + space_tab_offset(*page),
		},
		Place::Plugin { space, plugin } => TravelCoord {
			key: format!("plugin:{space}:{plugin}").into(),
			depth,
			column: space_col(space.as_ref()) + 4,
		},
		Place::NoSpace(page) => TravelCoord {
			key: format!("no-space:{}", page.name()).into(),
			depth,
			column: (2 + open_spaces.len()) * SPACE_STRIDE + space_tab_offset(*page),
		},
		Place::Settings => TravelCoord { key: "settings".into(), depth, column: (3 + open_spaces.len()) * SPACE_STRIDE },
		Place::Study => TravelCoord {
			key: "study".into(),
			depth,
			column: active_space.map_or((2 + open_spaces.len()) * SPACE_STRIDE, space_col),
		},
		Place::Deadline(id) => TravelCoord {
			key: format!("deadline:{id}").into(),
			depth,
			column: active_space.map_or((2 + open_spaces.len()) * SPACE_STRIDE, space_col),
		},
		Place::SavedLesson(id) => TravelCoord {
			key: format!("lesson:{id}").into(),
			depth,
			column: active_space.map_or((2 + open_spaces.len()) * SPACE_STRIDE, space_col),
		},
		Place::Mock { space, mock } => TravelCoord {
			key: format!("mock:{space}:{mock}").into(),
			depth,
			column: space_col(space.as_ref()),
		},
		Place::CheatSheet(id) => TravelCoord {
			key: format!("sheet:{id}").into(),
			depth,
			column: active_space.map_or((2 + open_spaces.len()) * SPACE_STRIDE, space_col),
		},
		Place::Gone(path) => TravelCoord {
			key: format!("gone:{path}").into(),
			depth,
			column: (3 + open_spaces.len()) * SPACE_STRIDE,
		},
	}
}

/// Direction to travel from `from` to `to`, or `None` when both coordinates name the same page.
pub(crate) fn way_between(from: &TravelCoord, to: &TravelCoord) -> Option<TravelWay> {
	if from.key == to.key {
		return None;
	}
	if from.depth != to.depth {
		return Some(if to.depth > from.depth { TravelWay::Up } else { TravelWay::Down });
	}
	Some(if to.column < from.column { TravelWay::Left } else { TravelWay::Right })
}

fn compose_travel(
	size: Size<Pixels>,
	way: TravelWay,
	progress: f32,
	(outgoing, outgoing_is_lesson): (Option<PageRenderer>, bool),
	(incoming, incoming_is_lesson): (PageRenderer, bool),
	window: &mut Window,
	cx: &mut App,
) -> AnyElement {
	let room = Room::of(size);
	let (w, h) = (f32::from(size.width), f32::from(size.height));
	let out_el = outgoing.map(|render| window.with_element_namespace("travel-out", |window| render(room, window, cx)));
	let in_el = incoming(room, window, cx);
	let (page_bg, dot_fg) = {
		let t = &cx.look().tokens;
		(t.surface.page, t.text.one)
	};
	let host = div().relative().size_full().overflow_hidden();
	match way {
		TravelWay::Right => {
			let span = w + TRAVEL_GAP;
			host
				.children(out_el.map(|el| div().absolute().top_0().left(px(-span * progress)).w(size.width).h(size.height).child(el)))
				.child(div().absolute().top_0().left(px(span * (1. - progress))).w(size.width).h(size.height).child(in_el))
				.into_any_element()
		}
		TravelWay::Left => {
			let span = w + TRAVEL_GAP;
			host
				.children(out_el.map(|el| div().absolute().top_0().left(px(span * progress)).w(size.width).h(size.height).child(el)))
				.child(div().absolute().top_0().left(px(-span * (1. - progress))).w(size.width).h(size.height).child(in_el))
				.into_any_element()
		}
		TravelWay::Up => {
			let sheet = div()
				.absolute()
				.top(px(h * (1. - progress)))
				.left_0()
				.w(size.width)
				.h(size.height)
				.bg(page_bg)
				.children((!incoming_is_lesson).then(|| pixel::dot_grid_backdrop(dot_fg)))
				.child(div().relative().size_full().child(in_el));
			host
				.children(out_el.map(|el| div().absolute().inset_0().child(el)))
				.child(sheet)
				.into_any_element()
		}
		TravelWay::Down => {
			let sheet = out_el.map(|el| {
				div()
					.absolute()
					.top(px(h * progress))
					.left_0()
					.w(size.width)
					.h(size.height)
					.bg(page_bg)
					.children((!outgoing_is_lesson).then(|| pixel::dot_grid_backdrop(dot_fg)))
					.child(div().relative().size_full().child(el))
			});
			host
				.child(div().absolute().inset_0().child(in_el))
				.children(sheet)
				.into_any_element()
		}
	}
}

#[cfg(test)]
mod tests {
	use gpui_kit::TestAppContext;

	use super::*;

	fn sample_spaces() -> Vec<Space> {
		vec![
			Space { id: "spc_a".into(), name: "Linear".into(), color_index: 0, closed: false, found: Vec::new(), file_count: 0 },
			Space { id: "spc_b".into(), name: "Physics".into(), color_index: 2, closed: false, found: Vec::new(), file_count: 0 },
		]
	}

	#[test]
	fn horizontal_and_vertical_travel_directions_follow_top_bar_order_and_depth() {
		let spaces = sample_spaces();
		let coord = |p: &Place, active: Option<&str>| place_coord(p, &spaces, active);

		let home = coord(&Place::Home, None);
		let ask_new = coord(&Place::Ask(None), None);
		let ask_old = coord(&Place::Ask(Some("c1".into())), None);
		let spc_a_prog = coord(&Place::Space { id: "spc_a".into(), page: SpacePage::Progress }, Some("spc_a"));
		let spc_a_files = coord(&Place::Space { id: "spc_a".into(), page: SpacePage::Files }, Some("spc_a"));
		let spc_b_prog = coord(&Place::Space { id: "spc_b".into(), page: SpacePage::Progress }, Some("spc_b"));
		let settings = coord(&Place::Settings, None);
		let study = coord(&Place::Study, Some("spc_a"));
		let deadline = coord(&Place::Deadline("dl_1".into()), Some("spc_a"));
		let lesson = coord(&Place::SavedLesson("chat_1".into()), Some("spc_a"));

		assert_eq!(way_between(&home, &home), None);
		assert_eq!(way_between(&ask_new, &ask_old), None, "switching chats on Ask stays on the same page");
		assert_eq!(way_between(&home, &ask_new), Some(TravelWay::Right));
		assert_eq!(way_between(&ask_new, &home), Some(TravelWay::Left));
		assert_eq!(way_between(&home, &spc_a_prog), Some(TravelWay::Right));
		assert_eq!(way_between(&spc_a_prog, &spc_a_files), Some(TravelWay::Right));
		assert_eq!(way_between(&spc_a_files, &spc_a_prog), Some(TravelWay::Left));
		assert_eq!(way_between(&spc_a_files, &spc_b_prog), Some(TravelWay::Right));
		assert_eq!(way_between(&spc_b_prog, &settings), Some(TravelWay::Right));
		assert_eq!(way_between(&settings, &home), Some(TravelWay::Left));
		assert_eq!(way_between(&spc_a_prog, &deadline), Some(TravelWay::Up));
		assert_eq!(way_between(&spc_a_prog, &study), Some(TravelWay::Up));
		assert_eq!(way_between(&deadline, &lesson), Some(TravelWay::Up));
		assert_eq!(way_between(&lesson, &spc_a_prog), Some(TravelWay::Down));
		assert_eq!(way_between(&deadline, &home), Some(TravelWay::Down));
	}

	#[gpui_kit::test]
	fn reduced_motion_skips_page_travel_immediately(cx: &mut TestAppContext) {
		let dummy: PageRenderer = Rc::new(|_, _, _| div().into_any_element());
		cx.update(|cx| {
			cx.set_reduce_motion(true);
			assert!(PageTravel::start(Some(dummy.clone()), false, TravelWay::Right, cx).is_none());
			cx.set_reduce_motion(false);
			assert!(PageTravel::start(Some(dummy), false, TravelWay::Right, cx).is_some());
		});
	}
}
