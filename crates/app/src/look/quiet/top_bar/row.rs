//! The tab row: the tabs that fit in their order, the open one always, "N more" for the rest and
//! "+". When the row changes (a tab folds or unfolds, a tab grows its `⋮`), each tile travels from
//! where it was to its new place on the Zen spring; its place in the layout is where it ends, and
//! while it travels it is drawn moved from there. Every tile starts its trip together on the same
//! spring, so two tiles never cross. A tile new to the row rides in from the end of the tile before
//! it, and a tile is drawn only up to the next one and the row's end, so one that joins the row is
//! uncovered as the row moves out of its way, and one that the row's end overtakes, as a window
//! narrows faster than it travels, never covers the keys after the row. A tile that leaves the row
//! rides out the same way: it goes to where the tile before it ends, and the tiles after it cover
//! it. While the bar moves to two lines, its row's line keeps its one-line room until it has
//! dropped, so the row keeps the tabs it showed before the move and cuts what does not fit yet at
//! its end, rather than fold a tab the second line shows again. Under Reduce Motion tiles and the
//! lit glass are there at once.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::time::Instant;

use gpui_kit::base::ElementExt as _;
use gpui_kit::component::h_flex;
use gpui_kit::prelude::*;
use gpui_kit::{
	Anchor, AnyElement, App, Bounds, ContentMask, ElementId, Entity, GlobalElementId, InspectorElementId, LayoutId, Pixels, SharedString, TestSupportExt as _, Window, container_query, div, point, px,
};

use super::lit::{Glide, LitNow, lit_glass};
use super::menus::plus_tab;
use super::tabs::{Tab, TabLook, rest_width, tab_tile, tail_width, width};
use crate::derive::bar_tabs::{Row, RowIn, Shows, Tile, lay_out, riding_out};
use crate::derive::time_left::NearestDays;
use crate::frame::Frame;
use crate::kit::bar_tile::{self, GAP, PAD_X};
use crate::kit::menu::{self, MenuEnd, MenuItem};
use crate::kit::reg_fills;
use crate::kit::words::{Role, Words, bar_width_of};
use crate::look::ActiveLook as _;
use crate::look::compose::FrameParts;
use crate::motion::spring::{Channel, Spring, ZEN};
use crate::pages::{Place, SpacePage};

/// Closer than this, in points, a traveling tile is at rest: the last step is under a pixel.
const REST: f64 = 0.5;
/// Closer than this share of the way, a tag that leaves or comes back is at rest.
const TAG_REST: f64 = 0.001;

/// What the row keeps between frames.
struct RowState {
	/// The moment its springs count their seconds from.
	epoch: Instant,
	/// The open tab's key and its width as last drawn, crumb and all.
	open_drawn: Option<(SharedString, f32)>,
	/// Each shown tile's left edge, by its key.
	places: HashMap<SharedString, Channel>,
	/// The shown tiles' keys in order, and the open tab's: tiles travel only when these change.
	arranged: (Vec<SharedString>, Option<SharedString>),
	/// Every tile's key in the order last drawn, those riding out among them.
	drawn_order: Vec<SharedString>,
	/// The tabs "N more" held when it last showed, which it keeps as it rides out.
	more_held: Vec<SharedString>,
	/// The lit glass, with the key of the tab it is on.
	lit: Option<(SharedString, Glide)>,
	/// How much of each tag, and of each tab's `⋮` room, shows, by its name.
	tags: HashMap<String, Channel>,
	/// The room the open tab's tags and `⋮` took when it was last drawn.
	open_tail: f32,
	/// The row's left edge on screen this frame, read before its tiles are placed.
	left: Option<f32>,
	/// The left edge the tiles' places counted from when they were last placed.
	placed_from: Option<f32>,
	/// What the crumb before the row showed when the tiles were last placed.
	before: Option<(SharedString, bool)>,
	/// The open tab's key and the row's room on the last frame the bar was in one of its forms.
	settled_room: Option<(Option<SharedString>, f32)>,
}

/// Where the bar is between its forms this frame, as the row needs it.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum BarForm {
	Settled,
	ToOne,
	ToTwo,
}

fn tile_key(tile: Tile, tabs: &[Tab]) -> SharedString {
	match tile {
		Tile::Tab(at) => tabs[at].key.clone(),
		Tile::More => "more".into(),
		Tile::Plus => "plus".into(),
	}
}

/// What the row needs once its room is known.
struct RowParts {
	frame: Entity<Frame>,
	tabs: Vec<Tab>,
	look: TabLook,
	/// The open tab's crumb, which always shows with it.
	crumb: Option<AnyElement>,
	/// What a chat's crumb before the row shows: its title, and whether it is being renamed.
	before: Option<(SharedString, bool)>,
	plus: AnyElement,
	space_days: HashMap<SharedString, NearestDays>,
	/// The room the teacher's key will still take as it grows, so the row lays out for then.
	key_to_come: f32,
	/// Where the bar is between its forms this frame.
	form: Rc<Cell<BarForm>>,
}

/// The row: `tabs` in the room the bar leaves them, with the drag band's free room after them.
/// The tiles are chosen once the row's room is known, in the same frame, so a page whose keys take
/// more or less of the bar never shows a frame laid out for the old room.
pub(super) fn tab_row(parts: &FrameParts, tabs: Vec<Tab>, (crumb, before, key_to_come): (Option<AnyElement>, Option<(SharedString, bool)>, f32), look: TabLook, form: Rc<Cell<BarForm>>, window: &mut Window, cx: &mut App) -> AnyElement {
	let state = window
		.use_keyed_state(ElementId::Name("top-bar:row".into()), cx, |_, cx| {
			Rc::new(RefCell::new(RowState { epoch: cx.background_executor().now(), open_drawn: None, places: HashMap::new(), arranged: (Vec::new(), None), drawn_order: Vec::new(), more_held: Vec::new(), lit: None, tags: HashMap::new(), open_tail: 0., left: None, placed_from: None, before: None, settled_room: None }))
		})
		.read(cx)
		.clone();
	let row = RowParts { frame: parts.frame.clone(), tabs, look, crumb, before, plus: plus_tab(parts, window, cx), space_days: parts.space_days.clone(), key_to_come, form };
	let edge = state.clone();
	div()
		.id(reg_fills("tab-row", "the free room after the tabs is the bar's drag band"))
		.flex_1()
		.min_w_0()
		.h_full()
		// Read before the tiles are placed, so a row whose edge moved places them in the same frame.
		.on_prepaint(move |bounds, _, _| edge.borrow_mut().left = Some(f32::from(bounds.left())))
		.child(container_query(move |size, window, cx| row_in(row, &state, f32::from(size.width), window, cx)))
		.test_support()
		.into_any_element()
}

/// The least room the row takes with the open tab's name whole and its crumb at `crumb_least`:
/// every tab in its place, or the open tab with "N more" for the rest, then "+".
pub(super) fn least(tabs: &[Tab], look: TabLook, crumb_least: f32, window: &Window, cx: &App) -> f32 {
	let plus = f32::from(cx.look().tokens.size.bar_tile_h());
	let open = tabs.iter().find(|tab| tab.open).map_or(0., |tab| rest_width(tab, look, crumb_least, window, cx) + GAP);
	let others: Vec<f32> = tabs.iter().filter(|tab| !tab.open).map(|tab| rest_width(tab, look, 0., window, cx) + GAP).collect();
	let folded = if others.is_empty() { 0. } else { more_width(others.len(), window, cx) + GAP };
	open + others.iter().sum::<f32>().min(folded) + plus
}

/// How many of `tabs` a room shows, each with its tags and `⋮` at rest, as the bar's form and
/// look count them.
pub(super) fn shows(tabs: &[Tab], look: TabLook, window: &Window, cx: &App) -> Shows {
	let widths: Vec<f32> = tabs.iter().map(|tab| width(tab, look, true, window, cx)).collect();
	let more = |count: usize| more_width(count, window, cx);
	Shows::of(&widths, tabs.iter().position(|tab| tab.open), &more, f32::from(cx.look().tokens.size.bar_tile_h()), GAP)
}

/// Places count from the row's left edge. When the edge moves with the bar at rest because a
/// chat's crumb before the tabs came, went or shows other words, each place moves the other way, so
/// every tile sets out from where it was. While that crumb only grows or shrinks, with the window or
/// its room, and between the bar's forms, the tiles ride the edge.
fn follow_the_edge(kept: &mut RowState, settled: bool, before: Option<(SharedString, bool)>, spring: Option<Spring>, now: f64) {
	if let (Some(from), Some(left)) = (kept.placed_from, kept.left)
		&& from != left
		&& settled
		&& kept.before != before
	{
		for place in kept.places.values_mut() {
			let target = place.target();
			*place = Channel::at(place.advance(now) + f64::from(from - left), REST, now);
			place.to(target, spring, now);
		}
	}
	kept.placed_from = kept.left;
	kept.before = before;
}

fn row_in(row: RowParts, state: &Rc<RefCell<RowState>>, room: f32, window: &mut Window, cx: &mut App) -> AnyElement {
	let RowParts { frame, mut tabs, look, mut crumb, before, plus, space_days, key_to_come, form } = row;
	let end = room;
	let room = room - key_to_come;
	let now = cx.background_executor().now().saturating_duration_since(state.borrow().epoch).as_secs_f64();
	let spring = (!cx.reduce_motion()).then_some(ZEN);
	let tags_moving = share_tags(state, &mut tabs, spring, now);
	let open = tabs.iter().position(|tab| tab.open);
	let widths: Vec<f32> = tabs.iter().map(|tab| width(tab, look, false, window, cx)).collect();
	// The open tab as last drawn, since its crumb takes the room left over, with what its tags and
	// `⋮` gained or lost since, so the tiles after it are placed where it ends this frame.
	let drawn: Vec<f32> = tabs
		.iter()
		.zip(&widths)
		.map(|(tab, width)| match &state.borrow().open_drawn {
			Some((key, drawn)) if tab.open && *key == tab.key => *drawn - state.borrow().open_tail + tail_width(tab, false, window, cx),
			_ => *width,
		})
		.collect();
	state.borrow_mut().open_tail = open.map_or(0., |at| tail_width(&tabs[at], false, window, cx));
	let more = |count: usize| more_width(count, window, cx);
	let plus_w = f32::from(cx.look().tokens.size.bar_tile_h());
	let fold_room = room_to_fold_in(state, form.get(), open.map(|at| tabs[at].key.clone()), room);
	let holding = fold_room > room;
	let laid = lay_out(&RowIn { tabs: &widths, drawn: &drawn, open, more: &more, plus: plus_w, gap: GAP, room: fold_room });
	// The lit glass glides to the open tab's place and width at rest, with every tab's tags and `⋮`
	// where they are going, so it never turns back as they change.
	let at_rest = |widths: &[f32]| -> Vec<f32> { tabs.iter().zip(widths).map(|(tab, width)| width - tail_width(tab, false, window, cx) + tail_width(tab, true, window, cx)).collect() };
	let rest_drawn = at_rest(&drawn);
	let rest = lay_out(&RowIn { tabs: &at_rest(&widths), drawn: &rest_drawn, open, more: &more, plus: plus_w, gap: GAP, room: fold_room });

	let tile_width = |tile: Tile| match tile {
		Tile::Tab(at) => drawn[at],
		Tile::More => more(laid.hidden.len()),
		Tile::Plus => plus_w,
	};
	let (placed, held, mut moving) = place_tiles(state, &tabs, &laid, (&tile_width, &more), (form.get() == BarForm::Settled, before), (spring, now, tags_moving));
	let offsets: HashMap<SharedString, Pixels> = placed.iter().filter(|tile| !tile.riding).map(|tile| (tile.key.clone(), px(tile.left - tile.rest))).collect();
	let hidden_end = under_next(&placed, end, holding);
	let shown_spans = drawn_spans(&placed, &hidden_end);

	// The lit glass, on its way to the open tab's place at rest.
	let open_span = open.and_then(|at| Some((tabs[at].key.clone(), rest.tiles.iter().find(|(tile, _)| *tile == Tile::Tab(at))?.1, rest_drawn[at])));
	let lit_now = glide_lit(state, open_span, spring, now);
	moving |= lit_now.is_some_and(|lit| lit.moving);
	if moving {
		window.request_animation_frame();
	}
	let (along, lit_at_rest) = lit_now.map_or((1., true), |lit| (lit.along, !lit.moving));
	let gliding = lit_now.filter(|lit| lit.moving).map(|lit| {
		let (left, width) = lit.span();
		let tokens = &cx.look().tokens;
		let top = (tokens.size.bar_h - tokens.size.bar_tile_h()) / 2.;
		div().id(ElementId::Name("top-bar:lit-glide".into())).absolute().left(left).top(top).w(width).h(tokens.size.bar_tile_h()).child(lit_glass(cx)).test_support()
	});

	let offset = |key: &str| offsets.get(key).copied().unwrap_or_default();
	let mut plus = Some(plus);
	let mut tiles: Vec<AnyElement> = Vec::new();
	for &(tile, _) in &laid.tiles {
		let key = tile_key(tile, &tabs);
		let hide = hidden_end.get(&key).copied().unwrap_or(0.);
		let el = match tile {
			Tile::Tab(at) => {
				let tab = &tabs[at];
				let tile = tab_tile(Some(&frame), tab, if tab.open { crumb.take() } else { None }, (look, along, lit_at_rest), offset(&tab.key), window, cx);
				let tile = cut_end(tile, hide);
				if tab.open { measure_open(state, tab.key.clone(), tile) } else { tile }
			}
			Tile::More => {
				let hidden: Vec<&Tab> = laid.hidden.iter().map(|&at| &tabs[at]).collect();
				cut_end(traveling("more", offset("more"), more_tile(&frame, &hidden, &space_days, window, cx)), hide)
			}
			Tile::Plus => cut_end(traveling("plus", offset("plus"), plus.take().unwrap_or_else(|| div().into_any_element())), hide),
		};
		tiles.push(el);
	}
	// The tiles riding out, each where it is on its way, out of the row's flow, with no click or menu.
	let mut riders: Vec<AnyElement> = Vec::new();
	for tile in placed.iter().filter(|tile| tile.riding) {
		let drawn = match tabs.iter().position(|tab| tab.key == tile.key) {
			Some(at) => tab_tile(None, &tabs[at], None, (look, along, lit_at_rest), px(0.), window, cx),
			None => {
				let words = Words::new(more_words(held.len()), Role::Ui, cx.look().tokens.bar.ink).fixed().named("nav", "more-spaces");
				traveling("more", px(0.), bar_tile::still(cx).child(words).into_any_element())
			}
		};
		let hide = hidden_end.get(&tile.key).copied().unwrap_or(0.);
		riders.push(div().absolute().left(px(tile.left)).top_0().h_full().flex().items_center().child(cut_end(drawn, hide)).into_any_element());
	}
	div()
		.relative()
		.size_full()
		.flex()
		.items_center()
		.children(gliding)
		.children(shown_spans)
		.children(riders)
		// With too little room even for the open tab, "N more" and "+", the open tab's name gives way;
		// while the row keeps its tabs, it is cut at its end instead.
		.child(h_flex().min_w_0().when(holding, |tiles| tiles.flex_none()).gap(px(GAP)).items_center().children(tiles))
		.into_any_element()
}

/// The room the row folds its tabs in: while the bar moves to two lines with the same tab open, the
/// room it had in its last form, so it shows what it showed before.
fn room_to_fold_in(state: &Rc<RefCell<RowState>>, form: BarForm, open_key: Option<SharedString>, room: f32) -> f32 {
	let mut kept = state.borrow_mut();
	if form == BarForm::Settled {
		kept.settled_room = Some((open_key.clone(), room));
	}
	match &kept.settled_room {
		Some((key, before)) if form == BarForm::ToTwo && *key == open_key => room.max(*before),
		_ => room,
	}
}

/// Each tile as drawn this frame, in the row's order, those riding out among them, with the tabs
/// "N more" holds as it rides out, and whether the row still `moving` moves. A tile riding out is
/// gone once the row is at rest.
fn place_tiles(
	state: &Rc<RefCell<RowState>>,
	tabs: &[Tab],
	laid: &Row,
	(tile_width, more): (&dyn Fn(Tile) -> f32, &dyn Fn(usize) -> f32),
	(settled, before): (bool, Option<(SharedString, bool)>),
	(spring, now, mut moving): (Option<Spring>, f64, bool),
) -> (Vec<Placed>, Vec<usize>, bool) {
	let tab_at = |key: &SharedString| tabs.iter().position(|tab| tab.key == *key);
	let mut kept = state.borrow_mut();
	follow_the_edge(&mut kept, settled, before, spring, now);
	if !laid.hidden.is_empty() {
		kept.more_held = laid.hidden.iter().map(|&at| tabs[at].key.clone()).collect();
	}
	let held: Vec<usize> = (0..tabs.len()).filter(|&at| kept.more_held.contains(&tabs[at].key)).collect();
	let keys: Vec<SharedString> = laid.tiles.iter().map(|(tile, _)| tile_key(*tile, tabs)).collect();
	// A tile that left the row rides out while there is still a tile to draw for it.
	let more_key = tile_key(Tile::More, tabs);
	let order: Vec<(SharedString, bool)> =
		riding_out(&kept.drawn_order, &keys).into_iter().filter(|(key, riding)| !riding || tab_at(key).is_some() || (*key == more_key && !held.is_empty())).collect();
	kept.places.retain(|key, _| order.iter().any(|(drawn, _)| drawn == key));
	let arranged = (keys, tabs.iter().find(|tab| tab.open).map(|tab| tab.key.clone()));
	// A place that changes only because the open tab was measured anew is taken at once by a tile at
	// rest; a tile on its way just aims at it.
	let rearranged = kept.arranged != arranged;
	kept.arranged = arranged;
	let mut placed: Vec<Placed> = Vec::new();
	let mut staying = laid.tiles.iter();
	// Where the last tile that stays ends at rest, which a tile riding out after it goes to.
	let mut stays_end = 0.;
	for (key, riding) in order {
		let (rest, width, travel) = if riding {
			(stays_end, tab_at(&key).map_or_else(|| more(held.len()), |at| tile_width(Tile::Tab(at))), spring)
		} else {
			let Some(&(tile, x)) = staying.next() else { break };
			stays_end = x + tile_width(tile) + GAP;
			let on_its_way = kept.places.get(&key).is_some_and(Channel::moving);
			(x, tile_width(tile), if rearranged || on_its_way { spring } else { None })
		};
		// A tile new to the row rides in from where the tile before it that stays ends this frame.
		let from = placed.iter().rfind(|tile| !tile.riding).map_or(rest, |tile| tile.left + tile.width + GAP);
		let place = kept.places.entry(key.clone()).or_insert_with(|| Channel::at(f64::from(from), REST, now));
		place.to(f64::from(rest), travel, now);
		let left = place.advance(now) as f32;
		moving |= place.moving();
		placed.push(Placed { key, rest, left, width, riding });
	}
	let gone: Vec<SharedString> = placed.iter().filter(|tile| tile.riding && !moving).map(|tile| tile.key.clone()).collect();
	placed.retain(|tile| !gone.contains(&tile.key));
	kept.places.retain(|key, _| !gone.contains(key));
	kept.drawn_order = placed.iter().map(|tile| tile.key.clone()).collect();
	(placed, held, moving)
}

/// Sends each tag toward showing, or toward leaving while the page says its words, and each tab's
/// `⋮` room toward showing while it is the open space's, on the spring the tiles travel on, so its
/// tab's width follows in one move and the tiles after it with it. Gives whether one still moves.
fn share_tags(state: &Rc<RefCell<RowState>>, tabs: &mut [Tab], spring: Option<Spring>, now: f64) -> bool {
	let more_of = |tab: &Tab| format!("more-{}", tab.key);
	let mut kept = state.borrow_mut();
	kept.tags.retain(|thing, _| tabs.iter().any(|tab| more_of(tab) == *thing || tab.tags.iter().any(|tag| tag.thing == *thing)));
	let mut moving = false;
	let mut share = |thing: String, show: bool| {
		let target = if show { 1. } else { 0. };
		let share = kept.tags.entry(thing).or_insert_with(|| Channel::at(target, TAG_REST, now));
		share.to(target, spring, now);
		let shown = share.advance(now).clamp(0., 1.) as f32;
		moving |= share.moving();
		shown
	};
	for tab in tabs.iter_mut() {
		tab.more = share(more_of(tab), tab.has_more());
		for tag in &mut tab.tags {
			tag.shown = share(tag.thing.clone(), !tag.said);
		}
	}
	moving
}

/// Sends the lit glass to the open tab's key, left edge and width, and gives where it is at `now`;
/// none, and forgotten, with no tab open.
fn glide_lit(state: &Rc<RefCell<RowState>>, open: Option<(SharedString, f32, f32)>, spring: Option<Spring>, now: f64) -> Option<LitNow> {
	let mut kept = state.borrow_mut();
	let Some((key, left, width)) = open else {
		kept.lit = None;
		return None;
	};
	let (left, width) = (f64::from(left), f64::from(width));
	match &mut kept.lit {
		Some((on, glide)) => {
			glide.go(left, width, spring, now);
			*on = key;
		}
		None => kept.lit = Some((key, Glide::at(left, width, now))),
	}
	kept.lit.as_mut().map(|(_, glide)| glide.advance(now))
}

/// A tile as drawn this frame: its key, its place at rest, its left edge and width as drawn, and
/// whether it rides out of the row.
struct Placed {
	key: SharedString,
	rest: f32,
	left: f32,
	width: f32,
	riding: bool,
}

/// How much of each tile's right end lies under the tiles after it, or past the row's `end` while
/// it travels or the row is `holding` its tabs, and is not drawn. Two tabs that join the row
/// together ride in from the same place, so a tile is cut at the nearest of all the tiles after it,
/// not only the next. Otherwise a tile at rest is never cut at the end, as the open tab whose name
/// gives way in too little room.
fn under_next(placed: &[Placed], end: f32, holding: bool) -> HashMap<SharedString, f32> {
	let mut cuts = HashMap::new();
	let mut nearest_after = f32::INFINITY;
	for tile in placed.iter().rev() {
		let past_the_end = tile.left + tile.width - if holding { end } else { end.max(tile.rest + tile.width) };
		cuts.insert(tile.key.clone(), (tile.left + tile.width + GAP - nearest_after).max(past_the_end).clamp(0., tile.width));
		nearest_after = nearest_after.min(tile.left);
	}
	cuts
}

/// For the layout checks, each tile's span as it is drawn: none outside tests.
fn drawn_spans(placed: &[Placed], hidden_end: &HashMap<SharedString, f32>) -> Vec<AnyElement> {
	if !cfg!(test) {
		return Vec::new();
	}
	placed
		.iter()
		.map(|Placed { key, left, width, .. }| {
			let width = width - hidden_end.get(key).copied().unwrap_or(0.);
			div().id(ElementId::Name(format!("tab-shown:{key}").into())).absolute().left(px(*left)).top_0().w(px(width)).h_full().test_support().into_any_element()
		})
		.collect()
}

/// The open tab, measured as drawn, since its crumb's width is known only then.
fn measure_open(state: &Rc<RefCell<RowState>>, key: SharedString, tile: AnyElement) -> AnyElement {
	let state = state.clone();
	div()
		.flex()
		.min_w_0()
		.flex_shrink(1.)
		.on_prepaint(move |bounds: Bounds<Pixels>, window, _| {
			let drawn = Some((key.clone(), f32::from(bounds.size.width)));
			let mut kept = state.borrow_mut();
			// The next frame places the tiles after it by this width.
			if kept.open_drawn != drawn {
				kept.open_drawn = drawn;
				crate::motion::redraw_next_frame(window);
			}
		})
		.child(tile)
		.into_any_element()
}

/// `tile` drawn without its last `hide` points, which lie under the next tile while the row moves.
/// Its layout, and so the open tab's measure, stays whole.
fn cut_end(tile: AnyElement, hide: f32) -> AnyElement {
	if hide <= 0. { tile } else { CutEnd { child: tile, hide }.into_any_element() }
}

struct CutEnd {
	child: AnyElement,
	hide: f32,
}

impl CutEnd {
	/// The part drawn: all but the end, with room above, below and before for a ring or a squeeze.
	fn shown(&self, bounds: Bounds<Pixels>) -> ContentMask<Pixels> {
		let room = px(8.);
		ContentMask { bounds: Bounds::from_corners(point(bounds.left() - room, bounds.top() - room), point(bounds.right() - px(self.hide), bounds.bottom() + room)) }
	}
}

impl Element for CutEnd {
	type RequestLayoutState = ();
	type PrepaintState = ();

	fn id(&self) -> Option<ElementId> {
		None
	}

	fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
		None
	}

	fn request_layout(&mut self, _: Option<&GlobalElementId>, _: Option<&InspectorElementId>, window: &mut Window, cx: &mut App) -> (LayoutId, ()) {
		(self.child.request_layout(window, cx), ())
	}

	fn prepaint(&mut self, _: Option<&GlobalElementId>, _: Option<&InspectorElementId>, bounds: Bounds<Pixels>, _: &mut (), window: &mut Window, cx: &mut App) {
		let mask = self.shown(bounds);
		window.with_content_mask(Some(mask), |window| self.child.prepaint(window, cx));
	}

	fn paint(&mut self, _: Option<&GlobalElementId>, _: Option<&InspectorElementId>, bounds: Bounds<Pixels>, _: &mut (), _: &mut (), window: &mut Window, cx: &mut App) {
		let mask = self.shown(bounds);
		window.with_content_mask(Some(mask), |window| self.child.paint(window, cx));
	}
}

/// A tile that is not a tab, moved `offset` from its place while it travels.
fn traveling(key: &str, offset: Pixels, tile: AnyElement) -> AnyElement {
	div().id(ElementId::Name(format!("tab-tile:{key}").into())).relative().left(offset).flex_none().child(tile).test_support().into_any_element()
}

fn more_words(count: usize) -> String {
	format!("{count} more")
}

fn more_width(count: usize, window: &Window, cx: &App) -> f32 {
	2. * PAD_X + f32::from(bar_width_of(&more_words(count), Role::Ui, false, window, cx))
}

/// "N more": a menu of the folded tabs, each a space's name with its days left at the quiet tone.
/// Picking one opens it.
fn more_tile(frame: &Entity<Frame>, hidden: &[&Tab], space_days: &HashMap<SharedString, NearestDays>, window: &mut Window, cx: &mut App) -> AnyElement {
	let words = more_words(hidden.len());
	let trigger = bar_tile::words("nav", "more-spaces", words.clone(), cx).aria_label(words);
	let items = hidden
		.iter()
		.map(|tab| {
			let frame = frame.clone();
			let place = Place::Space { id: tab.space.id.clone(), page: SpacePage::Progress };
			MenuItem {
				id: SharedString::from(format!("open-{}", tab.key.replace(':', "-"))),
				square: Some(tab.space.color_index),
				label: tab.name(),
				end: space_days.get(&tab.space.id).map(|days| MenuEnd::Word(days.words.clone())),
				danger: false,
				on_pick: Rc::new(move |_, cx| frame.update(cx, |frame, cx| frame.go(place.clone(), cx))),
			}
		})
		.collect();
	menu::hanging("more-spaces-menu", trigger, Anchor::TopLeft, items, window, cx)
}
