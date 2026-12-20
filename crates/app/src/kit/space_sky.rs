//! The sky behind a chat in a space (`derive::space_sky`): the space's topics in the fog around the
//! glass, drawn with the Graph page's stars and links. Topics currently being learned light up in
//! the space's accent color with their connected links brightened, completed steps and studied
//! Graph topics light gently as done, and the rest stay a quiet dim constellation. Hovering any
//! unnamed star shows only its quiet topic name beside the star in the fog; clicking any star
//! opens that topic focused in the space's Graph without leaving the current lesson behind.

use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use gpui_kit::prelude::*;
use gpui_kit::{
	AnyElement, App, Bounds, ElementId, Entity, Font, FontWeight, Hsla, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, Point, SharedString, TestSupportExt as _, TextAlign,
	Window, canvas, div, point, px,
};

use crate::derive::graph::{Proj, Rect};
use crate::derive::graph_layout::{NAME_LINE, NAME_PX};
use crate::derive::sky_place::{SkyRoom, hover_name_pos};
use crate::derive::space_sky::{LessonFocus, SKY_NAME_PX, SkyHighlight, SkyLink, SkyPicture, SkyTopic, SkyTopics, Stood, TopicState, carried, lay_out, match_lesson_topics, places, topic_under};
use crate::frame::Frame;
use crate::kit::graph::{REST_LINK_ALPHA, paint_star, star_hsla, stroke_polyline_partial};
use crate::kit::words::shape_single_line;
use crate::look::ActiveLook as _;
use crate::look::derive_theme::ensure_contrast;
use crate::look::tint;
use crate::motion::moment::Moment;
use crate::motion::{self, Travel, redraw_next_frame};

/// The line height of a topic's name.
const NAME_LINE_H: f32 = NAME_LINE * SKY_NAME_PX / NAME_PX;
/// Scale factor for stars of the currently active learning topic so it stands out cleanly without glow.
const ACTIVE_STAR_SCALE: f32 = 1.25;
/// Contrast floor for active topic stars against the page ground, just over the 3.0 marks floor.
const ACTIVE_STAR_FLOOR: f64 = 3.05;

/// Latest quiet hover topic name painted on the sky, recorded only in macOS headless tests.
#[cfg(all(test, target_os = "macos"))]
#[derive(Clone, Debug)]
pub(crate) struct PaintedHoverName {
	pub(crate) text: String,
	pub(crate) bounds: Bounds<Pixels>,
}

#[cfg(all(test, target_os = "macos"))]
thread_local! {
	static LAST_HOVER_NAME: std::cell::RefCell<Option<PaintedHoverName>> = const { std::cell::RefCell::new(None) };
}

/// Returns the quiet hover topic name painted by the most recent sky frame (tests only).
#[cfg(all(test, target_os = "macos"))]
pub(crate) fn last_hover_name() -> Option<PaintedHoverName> {
	LAST_HOVER_NAME.with_borrow(Clone::clone)
}

/// What the sky behind a chat is drawn from.
pub(crate) struct SkyView<'a> {
	pub(crate) topics: &'a Arc<SkyTopics>,
	pub(crate) focus: LessonFocus,
	/// The page and the glass in it, as they stand this frame.
	pub(crate) room: SkyRoom,
	pub(crate) space: SharedString,
	pub(crate) frame: Entity<Frame>,
}

/// The layout the sky stands in, the topics and focus it was laid out from, and its cached resting
/// places and arrival ids so scroll frames at rest allocate nothing for the sky.
struct Laid {
	topics: Arc<SkyTopics>,
	focus: LessonFocus,
	highlight: SkyHighlight,
	picture: Rc<SkyPicture>,
	placed: Rc<Vec<(f32, f32)>>,
	ids: Rc<Vec<ElementId>>,
}

impl Laid {
	fn new(topics: Arc<SkyTopics>, focus: LessonFocus, highlight: SkyHighlight, picture: Rc<SkyPicture>) -> Rc<Laid> {
		let placed = Rc::new(picture.topics.iter().map(|topic| (topic.x, topic.y)).collect());
		let ids = Rc::new(picture.topics.iter().map(|topic| ElementId::Name(format!("sky:{}", topic.id).into())).collect());
		Rc::new(Laid { topics, focus, highlight, picture, placed, ids })
	}
}

/// What the sky keeps from frame to frame.
#[derive(Default)]
struct SkyState {
	laid: Option<Rc<Laid>>,
	/// The room at the last frame: a new layout waits for it to come to rest.
	last: Option<SkyRoom>,
	/// The layout the topics left when it last changed, for their way to the new one.
	travel: Option<SetOut>,
	/// The sky topic the pointer is currently over.
	hover: Option<String>,
	/// The sky topic a left-button press started on, so dragging off cancels the click.
	pressed: Option<String>,
}

/// The layout the topics left, where each stood then, and when.
#[derive(Clone)]
struct SetOut {
	old: Rc<SkyPicture>,
	stood: Rc<Stood>,
	began: Moment,
}

/// The layout the topics are leaving, where each stood, and the share of the way they have come.
struct Way {
	old: Rc<SkyPicture>,
	stood: Rc<Stood>,
	at: f32,
}

/// Quiet hover topic label state for an unnamed star under the pointer.
struct HoverLabel {
	topic_id: String,
	alpha: f32,
}

/// One frame of the sky: its layout, the room it stands in and where its topics stand, and how
/// much of it shows.
struct Drawn {
	picture: Rc<SkyPicture>,
	now: SkyRoom,
	placed: Rc<Vec<(f32, f32)>>,
	/// Each topic's share of its arrival, times the sky's.
	alpha: Vec<f32>,
	/// How much of the sky shows.
	shown: f32,
	/// Currently hovered topic id (any state) for subtle star lift.
	hovered: Option<String>,
	/// Quiet hover topic name for an unnamed star, smoothly faded in and out.
	hover_label: Option<HoverLabel>,
	/// While the topics travel to a new layout: the old one, whose links and names fade out as the
	/// new ones fade in.
	way: Option<Way>,
}

/// The sky under the page. None while the page has no room beside the glass, and once the sky has
/// faded out.
pub(crate) fn space_sky(view: SkyView<'_>, window: &mut Window, cx: &mut App) -> Option<AnyElement> {
	let room = view.room.holds_sky();
	let shown = motion::to("sky:shown", if room { 1. } else { 0. }, cx.look().moves.backdrop, Travel::Tone, window, cx).clamp(0., 1.);
	let state = window.use_keyed_state("space-sky", cx, |_, _| SkyState::default());
	let drawn = this_frame(&view, &state, room, shown, window, cx)?;
	let origin = Rc::new(Cell::new(Point::<Pixels>::default()));
	let hover_now = drawn.hovered.is_some();
	let painted = Rc::new(drawn);
	let move_origin = origin.clone();
	let move_state = state.clone();
	let move_drawn = painted.clone();
	let leave_state = state.clone();
	let down_origin = origin.clone();
	let down_state = state.clone();
	let down_drawn = painted.clone();
	let up_origin = origin.clone();
	let up_state = state.clone();
	let up_drawn = painted.clone();
	let up_topics = view.topics.clone();
	let up_space = view.space.clone();
	let up_frame = view.frame.clone();
	let prepaint_origin = origin;

	let box_el = div().id(ElementId::Name("space-sky".into())).absolute().inset_0();
	let box_el = if hover_now { box_el.cursor_pointer() } else { box_el.cursor_default() };
	let sky = box_el
		.on_mouse_move(move |event: &MouseMoveEvent, window, cx| {
			let at = local_point(event.position, move_origin.get());
			let next = topic_under(&move_drawn.picture, &move_drawn.placed, at).map(|i| move_drawn.picture.topics[i].id.clone());
			if move_state.read(cx).hover != next {
				move_state.update(cx, |s, _| s.hover = next);
				window.refresh();
			}
		})
		.on_hover(move |hovered, window, cx| {
			if !hovered {
				let had = {
					let s = leave_state.read(cx);
					s.hover.is_some() || s.pressed.is_some()
				};
				if had {
					leave_state.update(cx, |s, _| {
						s.hover = None;
						s.pressed = None;
					});
					window.refresh();
				}
			}
		})
		.on_mouse_down(MouseButton::Left, move |event: &MouseDownEvent, _, cx| {
			let at = local_point(event.position, down_origin.get());
			let hit = topic_under(&down_drawn.picture, &down_drawn.placed, at).map(|i| down_drawn.picture.topics[i].id.clone());
			down_state.update(cx, |s, _| s.pressed = hit);
		})
		.on_mouse_up(MouseButton::Left, move |event: &MouseUpEvent, window, cx| {
			let pressed = up_state.update(cx, |s, _| s.pressed.take());
			let at = local_point(event.position, up_origin.get());
			let hit = topic_under(&up_drawn.picture, &up_drawn.placed, at).map(|i| up_drawn.picture.topics[i].id.clone());
			if let (Some(started), Some(released)) = (pressed, hit)
				&& started == released
			{
				up_state.update(cx, |s, _| s.hover = None);
				let (target, fallback) = up_topics.graph_targets(&released);
				up_frame.update(cx, |frame, cx| frame.open_space_graph_topic(up_space.clone(), target, fallback, cx));
				window.refresh();
			}
		})
		.child(canvas(move |bounds, _, _| prepaint_origin.set(bounds.origin), move |bounds, (), window, cx| paint_sky(&painted, bounds, window, cx)).size_full())
		.test_support();
	Some(sky.into_any_element())
}

fn local_point(pointer: Point<Pixels>, origin: Point<Pixels>) -> (f32, f32) {
	(f32::from(pointer.x - origin.x), f32::from(pointer.y - origin.y))
}

/// How far the topics are on their way from the layout they left.
fn on_the_way(from: Option<&SetOut>, window: &mut Window, cx: &App) -> Option<Way> {
	from.map(|from| Way { old: from.old.clone(), stood: from.stood.clone(), at: from.began.at(cx.look().moves.glide, Duration::ZERO, Travel::Place, window, cx) })
}

/// Resolves the active `Laid` snapshot and optional layout transition for this frame, returning
/// `(laid, travel, laid_changed)`. Returns `None` while the room cannot hold a sky and none existed.
fn resolve_laid(
	view: &SkyView<'_>,
	laid: Option<Rc<Laid>>,
	travel: Option<SetOut>,
	(room, resting): (bool, bool),
	window: &mut Window,
	cx: &mut App,
) -> Option<(Rc<Laid>, Option<SetOut>, bool)> {
	let now = &view.room;
	let other_room = laid.as_ref().is_some_and(|laid| laid.picture.room != *now);
	let new_topics = laid.as_ref().is_none_or(|laid| !Arc::ptr_eq(&laid.topics, view.topics) && *laid.topics != **view.topics);
	let new_focus = laid.as_ref().is_none_or(|laid| laid.focus != view.focus);
	let new_input = new_topics || new_focus;
	if other_room && !resting {
		// Laid out once the room rests: until then the topics are carried with the glass.
		redraw_next_frame(window);
	}
	match laid {
		Some(old) if room && (new_input || (other_room && resting)) => {
			let highlight = if new_input { match_lesson_topics(&view.topics.graph, &view.focus) } else { old.highlight.clone() };
			let same_data = !new_topics && highlight == old.highlight;
			if let Some(kept) = same_data.then(|| carried(&old.picture, now)).flatten() {
				return Some((Laid::new(view.topics.clone(), view.focus.clone(), highlight, Rc::new(kept)), travel, true));
			}
			let fresh = lay_out(&view.topics.graph, now, &highlight);
			if fresh == *old.picture {
				let next = Rc::new(Laid {
					topics: view.topics.clone(),
					focus: view.focus.clone(),
					highlight,
					picture: old.picture.clone(),
					placed: old.placed.clone(),
					ids: old.ids.clone(),
				});
				return Some((next, travel, true));
			}
			let way = on_the_way(travel.as_ref(), window, cx);
			let stood_now = places(&old.picture, now, way.as_ref().map(|way| (way.stood.as_ref(), way.at)));
			let stood: Stood = old.picture.topics.iter().map(|topic| topic.id.clone()).zip(stood_now).collect();
			let next_travel = Some(SetOut { old: old.picture.clone(), stood: Rc::new(stood), began: Moment::now(cx) });
			Some((Laid::new(view.topics.clone(), view.focus.clone(), highlight, Rc::new(fresh)), next_travel, true))
		}
		Some(old) => Some((old, travel, false)),
		None if room => {
			let highlight = match_lesson_topics(&view.topics.graph, &view.focus);
			let picture = lay_out(&view.topics.graph, now, &highlight);
			Some((Laid::new(view.topics.clone(), view.focus.clone(), highlight, Rc::new(picture)), None, true))
		}
		None => None,
	}
}

/// Lays the sky out anew when its topics, live lesson focus, or resting room changed, and works
/// out where each topic stands this frame.
fn this_frame(view: &SkyView<'_>, state: &Entity<SkyState>, room: bool, shown: f32, window: &mut Window, cx: &mut App) -> Option<Drawn> {
	let now = &view.room;
	let (laid, resting, travel, hover) = {
		let s = state.read(cx);
		(s.laid.clone(), s.last.as_ref() == Some(now), s.travel.clone(), s.hover.clone())
	};
	let Some((current, travel, laid_changed)) = resolve_laid(view, laid, travel, (room, resting), window, cx) else {
		if !resting {
			state.update(cx, |state, _| state.last = Some(now.clone()));
		}
		return None;
	};
	let had_travel = travel.is_some();
	let way = on_the_way(travel.as_ref(), window, cx).filter(|way| way.at < 1.);
	let next_travel = way.is_some().then_some(travel).flatten();
	let travel_changed = had_travel != next_travel.is_some() || laid_changed;
	let valid_hover = hover.as_ref().filter(|id| current.picture.topics.iter().any(|t| t.id == **id)).cloned();
	let hover_changed = valid_hover != hover;
	if laid_changed || !resting || travel_changed || hover_changed {
		let keep_laid = laid_changed.then(|| current.clone());
		state.update(cx, |state, _| {
			if let Some(laid) = keep_laid {
				state.laid = Some(laid);
			}
			if !resting {
				state.last = Some(now.clone());
			}
			state.travel = next_travel;
			if hover_changed {
				state.hover = valid_hover.clone();
			}
		});
	}
	if current.picture.topics.is_empty() || shown <= 0. {
		return None;
	}
	let placed = if way.is_none() && current.picture.room == *now {
		current.placed.clone()
	} else {
		Rc::new(places(&current.picture, now, way.as_ref().map(|way| (way.stood.as_ref(), way.at))))
	};
	let arrive = cx.look().moves.backdrop;
	let alpha = current.ids.iter().map(|id| Moment::first_drawn(id.clone(), window, cx).at(arrive, Duration::ZERO, Travel::Tone, window, cx) * shown).collect();
	let hover_unnamed = valid_hover.as_ref().filter(|id| current.picture.topics.iter().any(|t| t.id == **id && !t.named)).cloned();
	let hover_mv = {
		let h = cx.look().moves.hover;
		if hover_unnamed.is_some() { h.enter } else { h.leave }
	};
	let hover_alpha = motion::to("sky:hover-name", if hover_unnamed.is_some() { 1. } else { 0. }, hover_mv, Travel::Tone, window, cx).clamp(0., 1.);
	let held_topic = motion::held("sky:hover-topic", hover_unnamed, window, cx);
	let hover_label = held_topic.filter(|_| hover_alpha > 0.005).map(|topic_id| HoverLabel { topic_id, alpha: hover_alpha * shown });
	Some(Drawn { picture: current.picture.clone(), now: now.clone(), placed, alpha, shown, hovered: valid_hover, hover_label, way })
}

/// The pieces of `picture`'s links, carried into the room `now`.
fn carried_links(picture: &SkyPicture, now: &SkyRoom) -> Vec<SkyLink> {
	picture.links.iter().map(|link| SkyLink { from: picture.room.carry(now, link.from), to: picture.room.carry(now, link.to), active: link.active }).collect()
}

fn paint_sky(drawn: &Drawn, bounds: Bounds<Pixels>, window: &mut Window, cx: &mut App) {
	#[cfg(all(test, target_os = "macos"))]
	LAST_HOVER_NAME.with_borrow_mut(|slot| *slot = None);
	let origin = bounds.origin;
	let tokens = &cx.look().tokens;
	let font = Font { family: tokens.fonts.ui.into(), ..Font::default() };
	let active_font = Font { family: tokens.fonts.ui.into(), weight: FontWeight::MEDIUM, ..Font::default() };
	let active_star = ensure_contrast(tokens.active_spot, &[tokens.page()], ACTIVE_STAR_FLOOR, tokens.page());
	let active_link = tint::mix(tokens.text.two, active_star, 0.55).opacity(0.75 * drawn.shown);
	let inks = Inks {
		link: tokens.text.four.opacity(REST_LINK_ALPHA * drawn.shown),
		active_link,
		name: tokens.text.two,
		active_name: tokens.text.one,
		active_star,
		hover_star: tokens.text.three,
		font: &font,
		active_font: &active_font,
	};
	// The layout being left, by topic, and the topics that stay in the new one.
	let old: HashMap<&str, &SkyTopic> = drawn.way.iter().flat_map(|way| way.old.topics.iter().map(|topic| (topic.id.as_str(), topic))).collect();
	let staying: HashSet<&str> = drawn.way.iter().flat_map(|_| drawn.picture.topics.iter().map(|topic| topic.id.as_str())).collect();
	window.paint_layer(|window| paint_topics(drawn, origin, (&inks, &Leaving { old: &old, staying: &staying }), window, cx));
}

/// The layout the topics are leaving, by topic, and the topics that stay in the new one.
struct Leaving<'a> {
	old: &'a HashMap<&'a str, &'a SkyTopic>,
	staying: &'a HashSet<&'a str>,
}

/// The sky's links, stars, names, and quiet hover label this frame.
fn paint_topics(drawn: &Drawn, origin: Point<Pixels>, (inks, leaving): (&Inks<'_>, &Leaving<'_>), window: &mut Window, cx: &mut App) {
	let at = drawn.way.as_ref().map_or(1., |way| way.at);
	// The old links fade out as the topics leave them, and the new ones fade in.
	if let Some(way) = &drawn.way {
		paint_links(&carried_links(&way.old, &drawn.now), origin, (inks.link.opacity(1. - at), inks.active_link.opacity(1. - at)), window);
	}
	let link_pair = (inks.link.opacity(at), inks.active_link.opacity(at));
	if drawn.picture.room == drawn.now {
		paint_links(&drawn.picture.links, origin, link_pair, window);
	} else {
		paint_links(&carried_links(&drawn.picture, &drawn.now), origin, link_pair, window);
	}
	for ((topic, &(x, y)), &alpha) in drawn.picture.topics.iter().zip(drawn.placed.iter()).zip(&drawn.alpha) {
		if alpha <= 0.005 {
			continue;
		}
		let center = origin + point(px(x), px(y));
		let is_hovered = drawn.hovered.as_deref() == Some(topic.id.as_str());
		paint_stars(topic, center, alpha, is_hovered, inks, window, cx);
		// A name the new layout keeps stays; one it adds or wraps anew fades in as the old fades out.
		let before = leaving.old.get(topic.id.as_str()).filter(|before| before.named);
		let same = topic.named && before.is_some_and(|before| before.lines == topic.lines);
		let coming = if same { 1. } else { at };
		if topic.named {
			paint_name(topic, center, (alpha * coming, inks), window, cx);
		}
		if let Some(before) = before.filter(|_| !same) {
			paint_name(before, center, (alpha * (1. - at), inks), window, cx);
		}
	}
	if let Some(label) = &drawn.hover_label {
		paint_hover_name(drawn, label, origin, inks, window, cx);
	}
	// A topic the new layout no longer holds fades out where it stood.
	let Some(way) = &drawn.way else { return };
	for topic in way.old.topics.iter().filter(|topic| !leaving.staying.contains(topic.id.as_str())) {
		let Some(&(x, y)) = way.stood.get(&topic.id) else { continue };
		let (center, alpha) = (origin + point(px(x), px(y)), drawn.shown * (1. - at));
		paint_stars(topic, center, alpha, false, inks, window, cx);
		if topic.named {
			paint_name(topic, center, (alpha, inks), window, cx);
		}
	}
}

/// The pieces of the links: quiet background links first, then brightened active links on top.
fn paint_links(links: &[SkyLink], origin: Point<Pixels>, (rest, active): (Hsla, Hsla), window: &mut Window) {
	if rest.a > 0. {
		for link in links.iter().filter(|l| !l.active) {
			stroke_polyline_partial(&[link.from, link.to], Proj { k: 1., tx: 0., ty: 0. }, origin, 1., px(1.1), rest, window);
		}
	}
	if active.a > 0. {
		for link in links.iter().filter(|l| l.active) {
			stroke_polyline_partial(&[link.from, link.to], Proj { k: 1., tx: 0., ty: 0. }, origin, 1., px(1.6), active, window);
		}
	}
}

/// A topic's stars around `center`, `alpha` of the way in. Active topics paint in the space's
/// contrast-safe accent color, slightly larger; hovered dim stars lift gently.
fn paint_stars(topic: &SkyTopic, center: Point<Pixels>, alpha: f32, hovered: bool, inks: &Inks<'_>, window: &mut Window, cx: &App) {
	let side = if topic.state == TopicState::Active { topic.star * ACTIVE_STAR_SCALE } else { topic.star };
	for star in &topic.stars {
		let tone = match topic.state {
			TopicState::Active => inks.active_star,
			TopicState::Done => star_hsla(star.tone, cx),
			TopicState::Dim if hovered => inks.hover_star,
			TopicState::Dim => star_hsla(star.tone, cx),
		};
		paint_star(center + point(px(star.dx), px(star.dy)), side, tone.opacity(alpha), alpha >= 1., window);
	}
}

/// The inks and fonts used to paint the sky this frame.
struct Inks<'a> {
	link: Hsla,
	active_link: Hsla,
	name: Hsla,
	active_name: Hsla,
	active_star: Hsla,
	hover_star: Hsla,
	font: &'a Font,
	active_font: &'a Font,
}

/// A topic's name, its lines centered under its stars around `center`, `alpha` of the way in.
fn paint_name(topic: &SkyTopic, center: Point<Pixels>, (alpha, inks): (f32, &Inks<'_>), window: &mut Window, cx: &mut App) {
	if alpha <= 0.005 {
		return;
	}
	let (font, ink) = if topic.state == TopicState::Active { (inks.active_font, inks.active_name) } else { (inks.font, inks.name) };
	let at = center + point(px(0.), px(topic.name_dy));
	for (row, line) in topic.lines.iter().enumerate() {
		let shaped = shape_single_line(line, px(SKY_NAME_PX), font.clone(), ink.opacity(alpha), window);
		let left = at + point(-shaped.width / 2., px(row as f32 * NAME_LINE_H));
		if let Err(err) = shaped.paint(left, px(NAME_LINE_H), TextAlign::Left, None, window, cx) {
			eprintln!("[space-sky] a topic's name could not be drawn: {err:?}");
		}
	}
}

/// Wraps `text` to fit strictly inside `max_w` points (truncating a single oversized word with
/// `"…"` so narrow 100 px side bands never spill onto the chat or Study Plan glass).
fn fit_hover_lines(text: &str, max_w: f32, font: &Font, window: &Window) -> Vec<String> {
	let width = |s: &str| f32::from(shape_single_line(s, px(SKY_NAME_PX), font.clone(), Hsla::default(), window).width);
	let fit_word = |word: &str| -> String {
		if width(word) <= max_w {
			return word.to_owned();
		}
		let mut out = String::new();
		for ch in word.chars() {
			let candidate = format!("{out}{ch}…");
			if !out.is_empty() && width(&candidate) > max_w {
				break;
			}
			out.push(ch);
		}
		format!("{out}…")
	};
	let mut lines: Vec<String> = Vec::new();
	let mut cur = String::new();
	for word in text.split_whitespace() {
		let candidate = if cur.is_empty() { word.to_owned() } else { format!("{cur} {word}") };
		if !cur.is_empty() && width(&candidate) <= max_w {
			cur = candidate;
		} else {
			if !cur.is_empty() {
				lines.push(cur);
			}
			cur = fit_word(word);
		}
	}
	if !cur.is_empty() {
		lines.push(cur);
	}
	lines
}

/// Quiet, minimal floating topic name beside an unnamed hovered star: bare text straight on the
/// fog, wrapped to fit its fog band and positioned clear of the star, glass, and edges, with zero
/// card box or button.
fn paint_hover_name(drawn: &Drawn, label: &HoverLabel, origin: Point<Pixels>, inks: &Inks<'_>, window: &mut Window, cx: &mut App) {
	let Some(at) = drawn.picture.topics.iter().position(|t| t.id == label.topic_id && !t.named) else { return };
	let topic = &drawn.picture.topics[at];
	let max_w = drawn.now.hover_band_width(drawn.placed[at]);
	let raw_lines = fit_hover_lines(&topic.name, max_w, inks.font, window);
	let shaped: Vec<_> = raw_lines.iter().map(|line| shape_single_line(line, px(SKY_NAME_PX), inks.font.clone(), inks.name.opacity(label.alpha), window)).collect();
	let w = shaped.iter().map(|s| f32::from(s.width)).fold(0., f32::max);
	let h = shaped.len() as f32 * NAME_LINE_H;
	if w <= 0. || h <= 0. {
		return;
	}
	let taken: Vec<Rect> = drawn.picture.topics.iter().zip(drawn.placed.iter()).enumerate().filter(|&(i, _)| i != at).flat_map(|(_, (t, &spot))| t.takes(spot)).flatten().collect();
	let (lx, ly) = hover_name_pos(drawn.placed[at], topic.r, (w, h), &drawn.now, &taken);
	#[cfg(all(test, target_os = "macos"))]
	LAST_HOVER_NAME.with_borrow_mut(|slot| {
		*slot = Some(PaintedHoverName { text: topic.name.clone(), bounds: Bounds::new(origin + point(px(lx), px(ly)), gpui_kit::size(px(w), px(h))) });
	});
	for (row, line) in shaped.into_iter().enumerate() {
		let line_x = lx + (w - f32::from(line.width)) / 2.;
		let pos = origin + point(px(line_x), px(ly + row as f32 * NAME_LINE_H));
		if let Err(err) = line.paint(pos, px(NAME_LINE_H), TextAlign::Left, None, window, cx) {
			eprintln!("[space-sky] a hovered topic's name could not be drawn: {err:?}");
		}
	}
}
