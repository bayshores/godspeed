//! The tab row: the tabs that fit in their order, the open one always, "N more" for the rest and
//! "+". When the row changes (a tab folds or unfolds, a tab grows its `⋮`), each tile travels from
//! where it was to its new place on the Zen spring; its place in the layout is where it ends, and
//! while it travels it is drawn moved from there, carried along as the names, tags and `⋮` before
//! it glide, so it never turns back. Every tile starts its trip together on the same
//! spring, so two tiles never cross. A tile new to the row rides in from the end of the tile before
//! it, and a tile is drawn only up to the next one and the row's end, so one that joins the row is
//! uncovered as the row moves out of its way, and one that the row's end overtakes, as a window
//! narrows faster than it travels, never covers the keys after the row. A tile that leaves the row
//! rides out the same way: it goes to where the tile before it ends, and the tiles after it cover
//! it. While the bar moves to two lines, its row's line keeps its one-line room until it has
//! dropped, so the row keeps the tabs it showed before the move and cuts what does not fit yet at
//! its end, rather than fold a tab the second line shows again. The names share a crowded row's
//! room, less the room the bar keeps for the teacher's key to read "Needs you", as the bar's look
//! counts it (`derive::bar_tabs::names_in`): they follow the window's edge as it is dragged, and
//! travel on the tiles' spring when their room changes otherwise, cut at the row's end while they
//! are longer than it leaves them. Under Reduce Motion tiles, names and the lit glass are there at
//! once.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::time::Instant;

use gpui_kit::base::ElementExt as _;
use gpui_kit::component::h_flex;
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Bounds, ElementId, Entity, Pixels, SharedString, TestSupportExt as _, Window, container_query, div, px};

use super::cut::{Placed, cut_end, drawn_spans, under_next};
use super::lit::{Glide, LitNow, lit_glass};
use super::menus::plus_tab;
use super::more::{more_tile, more_width, more_words};
use super::tabs::{Tab, TabLook, grows, rest_width, tab_tile, width};
use crate::derive::bar_tabs::{Fill, Row, RowIn, Shows, Tile, lay_out, names_in, riding_out};
use crate::derive::time_left::NearestDays;
use crate::frame::Frame;
use crate::kit::bar_tile::{self, GAP};
use crate::kit::reg_fills;
use crate::kit::words::{Role, Words};
use crate::look::ActiveLook as _;
use crate::look::compose::FrameParts;
use crate::motion::room::Room;
use crate::motion::spring::{Channel, Spring, ZEN};

/// Closer than this, in points, a traveling tile is at rest: the last step is under a pixel.
const REST: f64 = 0.5;
/// Closer than this share of the way, a tag that leaves or comes back is at rest.
const TAG_REST: f64 = 0.001;

/// What the row keeps between frames.
struct RowState {
	/// The moment its springs count their seconds from.
	epoch: Instant,
	/// The open tab's key, its width as last drawn (crumb and all), and the room its name, tags and
	/// `⋮` took when it was drawn, kept together so they never disagree.
	open_drawn: Option<(SharedString, f32, f32)>,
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
	/// Each tab's name room, by the tab's key.
	names: HashMap<SharedString, Channel>,
	/// The window's width, the tabs' look and whether the bar was in one of its forms when the
	/// names were last sent.
	names_sent: Option<(f32, TabLook, bool)>,
	/// The row's left edge on screen this frame, read before its tiles are placed.
	left: Option<f32>,
	/// The left edge the tiles' places counted from when they were last placed.
	placed_from: Option<f32>,
	/// What the crumb before the row showed when the tiles were last placed.
	before: Option<(SharedString, bool)>,
	/// The open tab's key and the row's room on the last frame the bar was in one of its forms.
	settled_room: Option<(Option<SharedString>, f32)>,
	/// Each tab as last drawn, with its width, so one whose space is gone rides out as it was.
	last_tabs: Vec<(Tab, f32)>,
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
	/// The room the teacher's key will still take as it grows, so the row lays out for then; and the
	/// room past that the bar keeps for it to read "Needs you", which the names leave alone, so they
	/// never change as the teacher starts or stops waiting.
	key: (f32, f32),
	/// Where the bar is between its forms this frame.
	form: BarForm,
	/// The window narrowed in one step this frame, so the row is in its new layout on this frame.
	at_once: bool,
}

/// What stands beside the row's tabs: the open tab's crumb, what a chat's crumb before the row
/// shows, and the teacher key's growing and reserved widths.
pub(super) struct RowBeside {
	pub(super) crumb: Option<AnyElement>,
	pub(super) before: Option<(SharedString, bool)>,
	pub(super) key: (f32, f32),
}

/// The row: `tabs` in the room the bar leaves them, with the drag band's free room after them.
/// The tiles are chosen once the row's room is known, in the same frame, so a page whose keys take
/// more or less of the bar never shows a frame laid out for the old room.
pub(super) fn tab_row(parts: &FrameParts, tabs: Vec<Tab>, beside: RowBeside, look: TabLook, (form, at_once): (BarForm, bool), window: &mut Window, cx: &mut App) -> AnyElement {
	let RowBeside { crumb, before, key } = beside;
	let state = window
		.use_keyed_state(ElementId::Name("top-bar:row".into()), cx, |_, cx| {
			Rc::new(RefCell::new(RowState {
				epoch: cx.background_executor().now(),
				open_drawn: None,
				places: HashMap::new(),
				arranged: (Vec::new(), None),
				drawn_order: Vec::new(),
				more_held: Vec::new(),
				lit: None,
				tags: HashMap::new(),
				names: HashMap::new(),
				names_sent: None,
				left: None,
				placed_from: None,
				before: None,
				settled_room: None,
				last_tabs: Vec::new(),
			}))
		})
		.read(cx)
		.clone();
	let row = RowParts { frame: parts.frame.clone(), tabs, look, crumb, before, plus: plus_tab(parts, cx), space_days: parts.space_days.clone(), key, form, at_once };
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

/// The least room the row takes with every name at its least and the open tab's crumb at
/// `crumb_least`: every tab in its place, or the open tab with "N more" for the rest, then "+".
pub(super) fn least(tabs: &[Tab], crumb_least: f32, window: &Window, cx: &App) -> f32 {
	let plus = f32::from(cx.look().tokens.size.bar_tile_h());
	let open = tabs.iter().find(|tab| tab.open).map_or(0., |tab| rest_width(tab, crumb_least, window, cx) + GAP);
	let others: Vec<f32> = tabs.iter().filter(|tab| !tab.open).map(|tab| rest_width(tab, 0., window, cx) + GAP).collect();
	let folded = if others.is_empty() { 0. } else { more_width(others.len(), window, cx) + GAP };
	open + others.iter().sum::<f32>().min(folded) + plus
}

/// How many of `tabs` in `look` a room shows, each with its name `name` points and its tags and
/// `⋮` at rest, as the bar's form, its look and the names count them.
fn shows(tabs: &[Tab], look: TabLook, name: impl Fn(&Tab) -> f32, window: &Window, cx: &App) -> Shows {
	let widths: Vec<f32> = tabs.iter().map(|tab| width(tab, look, name(tab), true, window, cx)).collect();
	let more = |count: usize| more_width(count, window, cx);
	Shows::of(&widths, tabs.iter().position(|tab| tab.open), &more, f32::from(cx.look().tokens.size.bar_tile_h()), GAP)
}

/// What a room shows of the row (`derive::bar_tabs::Fill`), from its tabs in each look, the wide
/// look's rooms with the room its names leave free.
pub(super) fn fill((compact, compact_look): (&[Tab], TabLook), (wide, wide_look): (&[Tab], TabLook), window: &Window, cx: &App) -> Fill {
	let every_tab = |name: fn(&Tab) -> f32| shows(wide, wide_look, name, window, cx).every_tab() + spare(wide);
	Fill { compact: shows(compact, compact_look, |tab| tab.name_rooms.1, window, cx), wide: (every_tab(|tab| tab.name_rooms.1), every_tab(|tab| tab.name_rooms.0)) }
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
	let RowParts { frame, mut tabs, look, mut crumb, before, plus, space_days, key: (key_to_come, key_keeps), form, at_once } = row;
	let end = room;
	let room = room - key_to_come;
	let now = cx.background_executor().now().saturating_duration_since(state.borrow().epoch).as_secs_f64();
	let spring = (!cx.reduce_motion() && !at_once).then_some(ZEN);
	let tags_moving = share_tags(state, &mut tabs, (spring, now, at_once), window, cx);
	let open = tabs.iter().position(|tab| tab.open);
	let fold_room = room_to_fold_in(state, form, open.map(|at| tabs[at].key.clone()), room);
	let (names, names_moving) = share_names(state, &mut tabs, (look, fold_room - key_keeps, form), (spring, now), window, cx);
	// The fold counts each tab at its width at rest (its target name, tags and `⋮`), so no tab
	// folds while names or tags travel out, and the fold agrees with the lit glass's target.
	let widths: Vec<f32> = tabs.iter().zip(&names).map(|(tab, name)| width(tab, look, *name, true, window, cx)).collect();
	// Drop a measured open tab once another tab or no space is open, so returning never reuses it.
	if state.borrow().open_drawn.as_ref().is_some_and(|(key, _, _)| open.is_none_or(|at| tabs[at].key != *key)) {
		state.borrow_mut().open_drawn = None;
	}
	// The open tab as last drawn, since its crumb takes the room left over, with what its name, tags
	// and `⋮` gained or lost since, so the tiles after it are placed where it ends this frame.
	let open_grows = open.map_or(0., |at| grows(&tabs[at], tabs[at].name_w, false, window, cx));
	let drawn: Vec<f32> = tabs
		.iter()
		.map(|tab| match &state.borrow().open_drawn {
			Some((key, drawn, was_grows)) if tab.open && *key == tab.key => *drawn - *was_grows + open_grows,
			_ => width(tab, look, tab.name_w, false, window, cx),
		})
		.collect();
	let more = |count: usize| more_width(count, window, cx);
	let plus_w = f32::from(cx.look().tokens.size.bar_tile_h());
	// Names or leaving tags longer than the room leaves them, on their way out, are cut at the row's end.
	let shrinking = tabs.iter().zip(&names).any(|(tab, name)| tab.name_w > name + 0.01) || tabs.iter().any(|tab| tab.tags.iter().any(|tag| tag.leaves() && tag.room > 0.));
	let holding = fold_room > room || shrinking;
	let laid = lay_out(&RowIn { tabs: &widths, drawn: &drawn, open, more: &more, plus: plus_w, gap: GAP, room: fold_room });
	// The lit glass glides to the open tab's place and width at rest, with every tab's name, tags and
	// `⋮` where they are going, so it never turns back as they change.
	let rest_drawn: Vec<f32> = tabs
		.iter()
		.zip(&drawn)
		.zip(&names)
		.map(|((tab, drawn), name)| drawn - grows(tab, tab.name_w, false, window, cx) + grows(tab, *name, true, window, cx))
		.collect();
	let rest = lay_out(&RowIn { tabs: &widths, drawn: &rest_drawn, open, more: &more, plus: plus_w, gap: GAP, room: fold_room });

	let tile_width = |tile: Tile| match tile {
		Tile::Tab(at) => drawn[at],
		Tile::More => more(laid.hidden.len()),
		Tile::Plus => plus_w,
	};
	let gone = gone_tabs(state, &tabs);
	let (placed, held, mut moving) = place_tiles(state, (&tabs, &gone), &laid, (&tile_width, &more), (form == BarForm::Settled, before), (spring, now, tags_moving || names_moving));
	let gone = keep_tabs(state, (&tabs, &drawn), gone, &placed);
	let offsets: HashMap<SharedString, Pixels> = placed.iter().filter(|tile| !tile.riding).map(|tile| (tile.key.clone(), px(tile.left - tile.rest))).collect();
	let hidden_end = under_next(&placed, end, holding);
	let shown_spans = drawn_spans(&placed, &hidden_end);

	// The lit glass, on its way to a newly opened tab's place at rest, or riding with the open tab.
	let lit_now = glide_lit(state, lit_target(open, &tabs, &rest, &rest_drawn, &placed), spring, now);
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
				let tile = tab_tile(Some(&frame), tab, if tab.open { crumb.take() } else { None }, (along, lit_at_rest), offset(&tab.key), window, cx);
				let tile = cut_end(tile, hide);
				if tab.open { measure_open(state, tab.key.clone(), open_grows, tile) } else { tile }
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
		let drawn = match tabs.iter().chain(gone.iter().map(|(tab, _)| tab)).find(|tab| tab.key == tile.key) {
			Some(tab) => tab_tile(None, tab, None, (along, lit_at_rest), px(0.), window, cx),
			None => {
				let words = Words::new(more_words(held.len()), Role::Ui, cx.look().tokens.bar.ink).fixed();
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

/// The tabs drawn last whose space is gone, as they were drawn and no longer open, to ride out.
fn gone_tabs(state: &Rc<RefCell<RowState>>, tabs: &[Tab]) -> Vec<(Tab, f32)> {
	let kept = state.borrow();
	let riding = |tab: &Tab| kept.drawn_order.contains(&tab.key) && !tabs.iter().any(|now| now.key == tab.key);
	kept.last_tabs.iter().filter(|(tab, _)| riding(tab)).map(|(tab, width)| (Tab { open: false, crumb: false, ..tab.clone() }, *width)).collect()
}

/// Keeps each tab as drawn this frame with its width, and those of `gone` still riding out, which
/// it returns.
fn keep_tabs(state: &Rc<RefCell<RowState>>, (tabs, drawn): (&[Tab], &[f32]), gone: Vec<(Tab, f32)>, placed: &[Placed]) -> Vec<(Tab, f32)> {
	let gone: Vec<(Tab, f32)> = gone.into_iter().filter(|(tab, _)| placed.iter().any(|tile| tile.key == tab.key)).collect();
	state.borrow_mut().last_tabs = tabs.iter().cloned().zip(drawn.iter().copied()).chain(gone.iter().cloned()).collect();
	gone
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
	(tabs, gone): (&[Tab], &[(Tab, f32)]),
	laid: &Row,
	(tile_width, more): (&dyn Fn(Tile) -> f32, &dyn Fn(usize) -> f32),
	(settled, before): (bool, Option<(SharedString, bool)>),
	(spring, now, mut moving): (Option<Spring>, f64, bool),
) -> (Vec<Placed>, Vec<usize>, bool) {
	let tab_at = |key: &SharedString| tabs.iter().position(|tab| tab.key == *key);
	let gone_width = |key: &SharedString| gone.iter().find(|(tab, _)| tab.key == *key).map(|(_, width)| *width);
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
		riding_out(&kept.drawn_order, &keys).into_iter().filter(|(key, riding)| !riding || tab_at(key).is_some() || gone_width(key).is_some() || (*key == more_key && !held.is_empty())).collect();
	kept.places.retain(|key, _| order.iter().any(|(drawn, _)| drawn == key));
	let arranged = (keys, tabs.iter().find(|tab| tab.open).map(|tab| tab.key.clone()));
	// Tiles travel when the row's order or its open tab changes. A place that changes otherwise, as
	// the names, tags and `⋮` before it glide or the open tab is measured anew, carries its tile
	// along: one at rest is there at once, and one on its way keeps its way, so it never turns back.
	let rearranged = kept.arranged != arranged;
	kept.arranged = arranged;
	let mut placed: Vec<Placed> = Vec::new();
	let mut staying = laid.tiles.iter();
	// Where the last tile that stays ends at rest, which a tile riding out after it goes to.
	let mut stays_end = 0.;
	for (key, riding) in order {
		let (rest, width, travels) = if riding {
			let width = tab_at(&key).map(|at| tile_width(Tile::Tab(at))).or_else(|| gone_width(&key));
			(stays_end, width.unwrap_or_else(|| more(held.len())), true)
		} else {
			let Some(&(tile, x)) = staying.next() else { break };
			stays_end = x + tile_width(tile) + GAP;
			(x, tile_width(tile), rearranged)
		};
		// A tile new to the row rides in from where the tile before it that stays ends this frame.
		let from = placed.iter().rfind(|tile| !tile.riding).map_or(rest, |tile| tile.left + tile.width + GAP);
		let place = kept.places.entry(key.clone()).or_insert_with(|| Channel::at(f64::from(from), REST, now));
		// With no spring, as on the frame a window narrows in one step, every tile is at its place.
		if travels || spring.is_none() {
			place.to(f64::from(rest), spring, now);
		} else {
			place.slide(f64::from(rest) - place.target(), now);
		}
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

/// The room the names leave free, so they come to whole points without taking the row past its room
/// or folding a tab: half a point, and a point for each tag, whose words the layout rounds up to a
/// whole point.
fn spare(tabs: &[Tab]) -> f32 {
	0.5 + tabs.iter().flat_map(|tab| &tab.tags).filter(|tag| !tag.leaves()).count() as f32
}

/// Each tab's name room in `room`, the row's room less what the bar keeps for the teacher's key
/// (`derive::bar_tabs::names_in`), and each name sent toward
/// it: while the row only follows the window's edge, with the window's width changed and the look
/// and the bar's form not, a name slides with its room, so one at rest is there at once and one on
/// its way keeps its way; otherwise it travels on the spring the tiles travel on, so a change of the
/// look, the form, the page or the open tab never changes a name's width in one frame. With no
/// spring every name is at its room at once. Gives the rooms and whether a name still moves.
fn share_names(state: &Rc<RefCell<RowState>>, tabs: &mut [Tab], (look, room, form): (TabLook, f32, BarForm), (spring, now): (Option<Spring>, f64), window: &Window, cx: &App) -> (Vec<f32>, bool) {
	let open = tabs.iter().position(|tab| tab.open);
	let whole: Vec<f32> = tabs.iter().map(|tab| width(tab, look, tab.name_rooms.0, true, window, cx)).collect();
	let more = |count: usize| more_width(count, window, cx);
	let short = Shows::of(&whole, open, &more, f32::from(cx.look().tokens.size.bar_tile_h()), GAP).every_tab() - room;
	let rooms: Vec<(f32, f32)> = tabs.iter().map(|tab| tab.name_rooms).collect();
	let names: Vec<f32> = names_in(&rooms, open, short + spare(tabs)).into_iter().map(f32::floor).collect();
	let mut kept = state.borrow_mut();
	let sent = (f32::from(window.viewport_size().width), look, form == BarForm::Settled);
	let follows = kept.names_sent.replace(sent).is_some_and(|(width, was_look, settled)| width != sent.0 && was_look == sent.1 && settled && sent.2);
	kept.names.retain(|key, _| tabs.iter().any(|tab| tab.key == *key));
	let mut moving = false;
	for (tab, name) in tabs.iter_mut().zip(&names) {
		let channel = kept.names.entry(tab.key.clone()).or_insert_with(|| Channel::at(f64::from(*name), REST, now));
		if follows && spring.is_some() {
			channel.slide(f64::from(*name) - channel.target(), now);
		} else {
			channel.to(f64::from(*name), spring, now);
		}
		tab.name_w = channel.advance(now) as f32;
		moving |= channel.moving();
	}
	(names, moving)
}

/// Sends each tag's room toward open, or toward shut while the page says its words, and each tab's
/// `⋮` room toward showing while it is the open space's, on the spring the tiles travel on, so its
/// tab's width follows in one move and the tiles after it with it. A tag fades in once its room is
/// nearly open and out before its room closes (`motion::room`), so its words are never seen cut; with
/// `at_once` its fade is at its end on this frame. Gives whether a room still moves.
fn share_tags(state: &Rc<RefCell<RowState>>, tabs: &mut [Tab], (spring, now, at_once): (Option<Spring>, f64, bool), window: &mut Window, cx: &mut App) -> bool {
	let more_of = |tab: &Tab| format!("more-{}", tab.key);
	let mut kept = state.borrow_mut();
	kept.tags.retain(|thing, _| tabs.iter().any(|tab| more_of(tab) == *thing || tab.tags.iter().any(|tag| tag.thing == *thing)));
	let mut moving = false;
	let mut share = |thing: &str, show: bool| {
		let target = if show { 1. } else { 0. };
		let share = kept.tags.entry(thing.to_owned()).or_insert_with(|| Channel::at(target, TAG_REST, now));
		share.to(target, spring, now);
		let shown = share.advance(now).clamp(0., 1.) as f32;
		moving |= share.moving();
		shown
	};
	for tab in tabs.iter_mut() {
		tab.more = share(&more_of(tab), tab.has_more());
		for tag in &mut tab.tags {
			let id = ElementId::Name(format!("top-bar:tag:{}", tag.thing).into());
			let room = Room::moved_by(&id, !tag.leaves(), (|open: bool, _: &mut Window, _: &mut App| share(&tag.thing, open), at_once), window, cx);
			(tag.room, tag.fade) = (room.room, room.fade);
		}
	}
	moving
}

struct LitTarget {
	key: SharedString,
	rest: (f32, f32),
	drawn: (f32, f32),
}

fn lit_target(open: Option<usize>, tabs: &[Tab], rest: &Row, rest_drawn: &[f32], placed: &[Placed]) -> Option<LitTarget> {
	let at = open?;
	let key = tabs[at].key.clone();
	let rest_x = rest.tiles.iter().find(|(tile, _)| *tile == Tile::Tab(at))?.1;
	let drawn = placed.iter().find(|tile| !tile.riding && tile.key == key).map_or((rest_x, rest_drawn[at]), |tile| (tile.left, tile.width));
	Some(LitTarget { key, rest: (rest_x, rest_drawn[at]), drawn })
}

/// Sends the lit glass to a newly opened tab's place and width at rest, and gives where it is at
/// `now`; none, and forgotten, with no tab open. While the same tab stays open and the glass is at
/// rest on it, it stays part of the tab so resizing or folding never detaches it.
fn glide_lit(state: &Rc<RefCell<RowState>>, open: Option<LitTarget>, spring: Option<Spring>, now: f64) -> Option<LitNow> {
	let mut kept = state.borrow_mut();
	let Some(LitTarget { key, rest: (rest_left, rest_width), drawn: (drawn_left, drawn_width) }) = open else {
		kept.lit = None;
		return None;
	};
	match &mut kept.lit {
		Some((on, glide)) if *on == key && !glide.moving() => *glide = Glide::at(f64::from(drawn_left), f64::from(drawn_width), now),
		Some((on, glide)) => {
			glide.go(f64::from(rest_left), f64::from(rest_width), spring, now);
			*on = key;
		}
		None => kept.lit = Some((key, Glide::at(f64::from(drawn_left), f64::from(drawn_width), now))),
	}
	kept.lit.as_mut().map(|(_, glide)| glide.advance(now))
}

/// The open tab, measured as drawn, since its crumb's width is known only then.
fn measure_open(state: &Rc<RefCell<RowState>>, key: SharedString, grows: f32, tile: AnyElement) -> AnyElement {
	let state = state.clone();
	div()
		.flex()
		.min_w_0()
		.flex_shrink(1.)
		.on_prepaint(move |bounds: Bounds<Pixels>, window, _| {
			let width = f32::from(bounds.size.width);
			let mut kept = state.borrow_mut();
			let changed = kept.open_drawn.as_ref().is_none_or(|(was, w, _)| *was != key || *w != width);
			kept.open_drawn = Some((key.clone(), width, grows));
			// The next frame places the tiles after it by this width.
			if changed {
				crate::motion::redraw_next_frame(window);
			}
		})
		.child(tile)
		.into_any_element()
}

/// A tile that is not a tab, moved `offset` from its place while it travels.
fn traveling(key: &str, offset: Pixels, tile: AnyElement) -> AnyElement {
	div().id(ElementId::Name(format!("tab-tile:{key}").into())).relative().left(offset).flex_none().child(tile).test_support().into_any_element()
}
