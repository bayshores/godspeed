//! The sky behind a chat in a space (`derive::space_sky`): the space's topics in the fog around the
//! glass, drawn with the Graph page's stars and links. Each topic fades in once as it first
//! arrives, then stays still. The one thing the pointer does is find a topic not yet learned,
//! which shows its name and a `Teach me` key that starts a lesson on it.

use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use gpui_kit::component::v_flex;
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Bounds, ElementId, Entity, Font, Hsla, MouseMoveEvent, Pixels, Point, SharedString, TestSupportExt as _, TextAlign, Window, canvas, div, point, px};

use crate::derive::graph::{Proj, Rect};
use crate::derive::graph_layout::{NAME_LINE, NAME_PX};
use crate::derive::sky_place::{SkyRoom, card_zone, keeps_card};
use crate::derive::space_sky::{SKY_NAME_PX, SkyLink, SkyPicture, SkyTopic, SkyTopics, Stood, Teach, carried, dim_under, lay_out, places};
use crate::frame::Frame;
use crate::kit::graph::{REST_LINK_ALPHA, paint_star, star_hsla, stroke_polyline_partial};
use crate::kit::words::{Role, Words, shape_single_line, width_of};
use crate::kit::{glass, keys, reg_fills};
use crate::look::ActiveLook as _;
use crate::motion::moment::Moment;
use crate::motion::{self, Travel, redraw_next_frame};

/// Page prefix of the sky's test ids.
const PAGE: &str = "sky";
/// The line height of a topic's name.
const NAME_LINE_H: f32 = NAME_LINE * SKY_NAME_PX / NAME_PX;
/// The card under the pointer: its padding, the gap between its name and its key, and its widest.
const CARD_PAD_X: f32 = 16.;
const CARD_PAD_Y: f32 = 12.;
const CARD_GAP: f32 = 8.;
const CARD_W_MOST: f32 = 240.;

/// What the sky behind a chat is drawn from.
pub(crate) struct SkyView<'a> {
	pub(crate) topics: &'a Arc<SkyTopics>,
	/// The page and the glass in it, as they stand this frame.
	pub(crate) room: SkyRoom,
	pub(crate) space: SharedString,
	pub(crate) frame: Entity<Frame>,
}

/// The layout the sky stands in, the topics it was laid out from, and its cached resting places
/// and arrival ids so scroll frames at rest allocate nothing for the sky.
#[derive(Clone)]
struct Laid {
	topics: Arc<SkyTopics>,
	picture: Rc<SkyPicture>,
	placed: Rc<Vec<(f32, f32)>>,
	ids: Rc<Vec<ElementId>>,
}

impl Laid {
	fn new(topics: Arc<SkyTopics>, picture: Rc<SkyPicture>) -> Laid {
		let placed = Rc::new(picture.topics.iter().map(|topic| (topic.x, topic.y)).collect());
		let ids = Rc::new(picture.topics.iter().map(|topic| ElementId::Name(format!("sky:{}", topic.id).into())).collect());
		Laid { topics, picture, placed, ids }
	}
}

/// What the sky keeps from frame to frame.
#[derive(Default)]
struct SkyState {
	laid: Option<Laid>,
	/// The room at the last frame: a new layout waits for it to come to rest.
	last: Option<SkyRoom>,
	/// The layout the topics left when it last changed, for their way to the new one.
	travel: Option<SetOut>,
	/// The topic not yet learned the pointer is on.
	hover: Option<String>,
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
	/// While the topics travel to a new layout: the old one, whose links and names fade out as the
	/// new ones fade in.
	way: Option<Way>,
}

/// The sky under the page, and the card of the topic the pointer is on, over it. None while the
/// page has no room beside the glass, and once the sky has faded out.
pub(crate) fn space_sky(view: SkyView<'_>, window: &mut Window, cx: &mut App) -> (Option<AnyElement>, Option<AnyElement>) {
	let room = view.room.holds_sky();
	let shown = motion::to("sky:shown", if room { 1. } else { 0. }, cx.look().moves.backdrop, Travel::Tone, window, cx).clamp(0., 1.);
	let state = window.use_keyed_state("space-sky", cx, |_, _| SkyState::default());
	let Some(drawn) = this_frame(&view, &state, room, shown, window, cx) else { return (None, None) };
	let at_card = card_at(&state, &drawn, window, cx);
	let origin = Rc::new(Cell::new(Point::<Pixels>::default()));
	let track = tracker(&state, &drawn, at_card, &origin);
	let card = at_card.and_then(|at_card| card(&view, &state, &drawn, at_card, &track, window, cx));
	let painted = Rc::new(drawn);
	let (prepaint_origin, move_track, hover_track) = (origin.clone(), track.clone(), track);
	let sky = div()
		.id(reg_fills("space-sky", "the sky fills the page behind the chat"))
		.absolute()
		.inset_0()
		.on_mouse_move(move |event: &MouseMoveEvent, window, cx| move_track(event.position, window, cx))
		.on_hover(move |hovered, window, cx| {
			if !hovered {
				hover_track(window.mouse_position(), window, cx);
			}
		})
		.child(canvas(move |bounds, _, _| prepaint_origin.set(bounds.origin), move |bounds, (), window, cx| paint_sky(&painted, bounds, window, cx)).size_full())
		.test_support();
	(Some(sky.into_any_element()), card)
}

/// How far the topics are on their way from the layout they left.
fn on_the_way(from: Option<&SetOut>, window: &mut Window, cx: &App) -> Option<Way> {
	from.map(|from| Way { old: from.old.clone(), stood: from.stood.clone(), at: from.began.at(cx.look().moves.glide, Duration::ZERO, Travel::Place, window, cx) })
}

/// Lays the sky out anew when its topics changed or its room came to rest in another shape, and
/// works out where each topic stands this frame.
fn this_frame(view: &SkyView<'_>, state: &Entity<SkyState>, room: bool, shown: f32, window: &mut Window, cx: &mut App) -> Option<Drawn> {
	let now = &view.room;
	let (laid, last, travel) = {
		let state = state.read(cx);
		(state.laid.clone(), state.last.clone(), state.travel.clone())
	};
	let resting = last.as_ref() == Some(now);
	let other_room = laid.as_ref().is_some_and(|laid| laid.picture.room != *now);
	// Each reload of the space's progress brings new topics; only ones that differ are laid out.
	let new_topics = laid.as_ref().is_none_or(|laid| !Arc::ptr_eq(&laid.topics, view.topics) && *laid.topics != **view.topics);
	if other_room && !resting {
		// Laid out once the room rests: until then the topics are carried with the glass.
		redraw_next_frame(window);
	}
	let (current, travel) = match laid {
		Some(old) if room && (new_topics || (other_room && resting)) => match (!new_topics).then(|| carried(&old.picture, now)).flatten() {
			// The same topics in a page whose glass only moved keep their places where the fog
			// still holds them, carried as they were drawn.
			Some(kept) => (Laid::new(view.topics.clone(), Rc::new(kept)), travel),
			None => {
				let fresh = lay_out(&view.topics.graph, now);
				if fresh == *old.picture {
					(Laid { topics: view.topics.clone(), ..old }, travel)
				} else {
					// The topics set out for the new layout from where they stand now.
					let way = on_the_way(travel.as_ref(), window, cx);
					let stood_now = places(&old.picture, now, way.as_ref().map(|way| (way.stood.as_ref(), way.at)));
					let stood: Stood = old.picture.topics.iter().map(|topic| topic.id.clone()).zip(stood_now).collect();
					(Laid::new(view.topics.clone(), Rc::new(fresh)), Some(SetOut { old: old.picture, stood: Rc::new(stood), began: Moment::now(cx) }))
				}
			}
		},
		Some(old) => (if !new_topics { Laid { topics: view.topics.clone(), ..old } } else { old }, travel),
		None if room => (Laid::new(view.topics.clone(), Rc::new(lay_out(&view.topics.graph, now))), None),
		None => {
			state.update(cx, |state, _| state.last = Some(now.clone()));
			return None;
		}
	};
	let way = on_the_way(travel.as_ref(), window, cx).filter(|way| way.at < 1.);
	// The topics are kept once laid out, or when they hold what the laid ones did, so the next
	// frame finds them the same at once.
	let keep_laid = (room || !new_topics).then(|| current.clone());
	let travel = way.is_some().then_some(travel).flatten();
	state.update(cx, |state, _| {
		if let Some(laid) = keep_laid {
			state.laid = Some(laid);
		}
		state.last = Some(now.clone());
		state.travel = travel;
	});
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
	Some(Drawn { picture: current.picture, now: now.clone(), placed, alpha, shown, way })
}

/// The pieces of `picture`'s links, carried into the room `now`.
fn carried_links(picture: &SkyPicture, now: &SkyRoom) -> Vec<SkyLink> {
	picture.links.iter().map(|&(a, z)| (picture.room.carry(now, a), picture.room.carry(now, z))).collect()
}

/// How many wrapped lines `text` takes inside `max_w` points at `Role::Ui`.
fn wrapped_lines(text: &str, max_w: f32, window: &Window, cx: &App) -> usize {
	let space = f32::from(width_of(" ", Role::Ui, window, cx));
	let mut lines = 1usize;
	let mut line_w = 0f32;
	for word in text.split_whitespace() {
		let word_w = f32::from(width_of(word, Role::Ui, window, cx));
		if line_w > 0. && line_w + space + word_w > max_w {
			lines += 1;
			line_w = word_w;
		} else {
			line_w = if line_w == 0. { word_w } else { line_w + space + word_w };
		}
		if word_w > max_w {
			let extra = (word_w / max_w.max(1.)).ceil() as usize;
			lines += extra.saturating_sub(1);
			line_w = word_w % max_w.max(1.);
		}
	}
	lines
}

/// The topic not yet learned the pointer is on, and where its card stands: by its star, clear of
/// the glass, the other topics and the links where the fog has room.
fn card_at(state: &Entity<SkyState>, drawn: &Drawn, window: &Window, cx: &mut App) -> Option<(usize, Rect)> {
	let hover = state.read(cx).hover.clone()?;
	let Some(at) = drawn.picture.topics.iter().position(|topic| topic.id == hover && !topic.lit) else {
		state.update(cx, |state, _| state.hover = None);
		return None;
	};
	let topic = &drawn.picture.topics[at];
	let tokens = &cx.look().tokens;
	let name_w = f32::from(width_of(&topic.name, Role::Ui, window, cx));
	let key_w = f32::from(width_of("Teach me", Role::Key, window, cx)) + 2. * keys::TILE_PAD_X;
	let most = tokens.widen(CARD_W_MOST).max(key_w + 2. * CARD_PAD_X);
	let w = (name_w.max(key_w) + 2. * CARD_PAD_X).min(most).ceil();
	let lines = wrapped_lines(&topic.name, (w - 2. * CARD_PAD_X).max(1.), window, cx) as f32;
	let h = (2. * CARD_PAD_Y + lines * f32::from(tokens.type_.ui.line) + CARD_GAP + f32::from(tokens.size.key)).ceil();
	let taken: Vec<Rect> = drawn.picture.topics.iter().zip(drawn.placed.iter()).enumerate().filter(|&(i, _)| i != at).flat_map(|(_, (topic, &spot))| topic.takes(spot)).flatten().collect();
	let zone = card_zone(drawn.placed[at], topic.r, (w, h), &drawn.now, &taken, &carried_links(&drawn.picture, &drawn.now));
	Some((at, zone))
}

/// What the pointer does on the sky: finds the topic not yet learned it is on, and keeps that
/// topic while it stays on its star or its card.
type Track = Rc<dyn Fn(Point<Pixels>, &mut Window, &mut App)>;

fn tracker(state: &Entity<SkyState>, drawn: &Drawn, at_card: Option<(usize, Rect)>, origin: &Rc<Cell<Point<Pixels>>>) -> Track {
	let (state, picture, placed, origin) = (state.clone(), drawn.picture.clone(), drawn.placed.clone(), origin.clone());
	Rc::new(move |pointer, window, cx| {
		let at = (f32::from(pointer.x - origin.get().x), f32::from(pointer.y - origin.get().y));
		let now = state.read(cx).hover.clone();
		let kept = at_card.filter(|&(i, zone)| now.as_deref() == Some(picture.topics[i].id.as_str()) && keeps_card(placed[i], picture.topics[i].r, zone, at));
		let next = if kept.is_some() { now.clone() } else { dim_under(&picture, &placed, at).map(|i| picture.topics[i].id.clone()) };
		if next != now {
			state.update(cx, |state, _| state.hover = next);
			window.refresh();
		}
	})
}

/// The card of the topic not yet learned the pointer is on: its name and `Teach me`, by its star,
/// on glass that hides what the sky draws under it.
fn card(view: &SkyView<'_>, state: &Entity<SkyState>, drawn: &Drawn, (at, zone): (usize, Rect), track: &Track, window: &mut Window, cx: &mut App) -> Option<AnyElement> {
	let topic = &drawn.picture.topics[at];
	let opacity = Moment::first_drawn(ElementId::Name(format!("sky-card:{}", topic.id).into()), window, cx).at(cx.look().moves.pop.enter, Duration::ZERO, Travel::Tone, window, cx);
	let tokens = &cx.look().tokens;
	let (frame, space, done, lesson) = (view.frame.clone(), view.space.clone(), state.clone(), view.topics.teach(&topic.id));
	let teach = keys::plain(PAGE, "teach", "Teach me", cx).on_click(move |_, window, cx| {
		done.update(cx, |state, _| state.hover = None);
		frame.update(cx, |frame, cx| {
			match &lesson {
				Teach::Topic(id) => frame.start_topics_lesson(Some(space.clone()), vec![id.to_string()], cx),
				Teach::PathTopic(id) => frame.start_path_lesson(space.clone(), id.to_string(), cx),
			}
		});
		window.refresh();
	});
	let leave = track.clone();
	Some(
		v_flex()
			.id(ElementId::Name("sky:card".into()))
			.absolute()
			.left(px(zone.x0))
			.top(px(zone.y0))
			.w(px(zone.x1 - zone.x0))
			.h(px(zone.y1 - zone.y0))
			.occlude()
			.items_center()
			.justify_center()
			.gap(px(CARD_GAP))
			.px(px(CARD_PAD_X))
			.py(px(CARD_PAD_Y))
			.text_center()
			.opacity(opacity)
			.child(glass::over_words(tokens.glass.panel))
			.child(Words::new(topic.name.clone(), Role::Ui, tokens.text.one).wraps().named(PAGE, "name"))
			.child(teach)
			.on_hover(move |hovered, window, cx| {
				if !hovered {
					leave(window.mouse_position(), window, cx);
				}
			})
			.test_support()
			.into_any_element(),
	)
}

fn paint_sky(drawn: &Drawn, bounds: Bounds<Pixels>, window: &mut Window, cx: &mut App) {
	let origin = bounds.origin;
	let tokens = &cx.look().tokens;
	let font = Font { family: tokens.fonts.ui.into(), ..Font::default() };
	let inks = Inks { link: tokens.text.four.opacity(REST_LINK_ALPHA * drawn.shown), name: tokens.text.two, font: &font };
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

/// The sky's links, stars and names this frame.
fn paint_topics(drawn: &Drawn, origin: Point<Pixels>, (inks, leaving): (&Inks<'_>, &Leaving<'_>), window: &mut Window, cx: &mut App) {
	let at = drawn.way.as_ref().map_or(1., |way| way.at);
	// The old links fade out as the topics leave them, and the new ones fade in.
	if let Some(way) = &drawn.way {
		paint_links(&carried_links(&way.old, &drawn.now), (origin, inks.link.opacity(1. - at)), window);
	}
	if drawn.picture.room == drawn.now {
		paint_links(&drawn.picture.links, (origin, inks.link.opacity(at)), window);
	} else {
		paint_links(&carried_links(&drawn.picture, &drawn.now), (origin, inks.link.opacity(at)), window);
	}
	for ((topic, &(x, y)), &alpha) in drawn.picture.topics.iter().zip(drawn.placed.iter()).zip(&drawn.alpha) {
		if alpha <= 0.005 {
			continue;
		}
		let center = origin + point(px(x), px(y));
		paint_stars(topic, center, alpha, window, cx);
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
	// A topic the new layout no longer holds fades out where it stood.
	let Some(way) = &drawn.way else { return };
	for topic in way.old.topics.iter().filter(|topic| !leaving.staying.contains(topic.id.as_str())) {
		let Some(&(x, y)) = way.stood.get(&topic.id) else { continue };
		let (center, alpha) = (origin + point(px(x), px(y)), drawn.shown * (1. - at));
		paint_stars(topic, center, alpha, window, cx);
		if topic.named {
			paint_name(topic, center, (alpha, inks), window, cx);
		}
	}
}

/// The pieces of the links, in `ink`.
fn paint_links(links: &[SkyLink], (origin, ink): (Point<Pixels>, Hsla), window: &mut Window) {
	if ink.a <= 0. {
		return;
	}
	for &(a, z) in links {
		stroke_polyline_partial(&[a, z], Proj { k: 1., tx: 0., ty: 0. }, origin, 1., px(1.1), ink, window);
	}
}

/// A topic's stars around `center`, `alpha` of the way in.
fn paint_stars(topic: &SkyTopic, center: Point<Pixels>, alpha: f32, window: &mut Window, cx: &App) {
	for star in &topic.stars {
		let tone = star_hsla(star.tone, cx);
		paint_star(center + point(px(star.dx), px(star.dy)), topic.star, tone.opacity(alpha), alpha >= 1., window);
	}
}

/// The ink of the links, and the ink and font of the topics' names.
struct Inks<'a> {
	link: Hsla,
	name: Hsla,
	font: &'a Font,
}

/// A topic's name, its lines centered under its stars around `center`, `alpha` of the way in.
fn paint_name(topic: &SkyTopic, center: Point<Pixels>, (alpha, inks): (f32, &Inks<'_>), window: &mut Window, cx: &mut App) {
	if alpha <= 0.005 {
		return;
	}
	let at = center + point(px(0.), px(topic.name_dy));
	for (row, line) in topic.lines.iter().enumerate() {
		let shaped = shape_single_line(line, px(SKY_NAME_PX), inks.font.clone(), inks.name.opacity(alpha), window);
		let left = at + point(-shaped.width / 2., px(row as f32 * NAME_LINE_H));
		if let Err(err) = shaped.paint(left, px(NAME_LINE_H), TextAlign::Left, None, window, cx) {
			eprintln!("[space-sky] a topic's name could not be drawn: {err:?}");
		}
	}
}
