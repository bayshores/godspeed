//! The sky behind a chat in a space (`derive::space_sky`): the space's topics in the fog on both
//! sides of the glass, drawn with the Graph page's stars and links. Each topic fades in once as it
//! first arrives, then stays still. The one thing the pointer does is find a topic not yet
//! learned, which shows its name and a `Teach me` key that starts a lesson on it.

use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use gpui_kit::component::v_flex;
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Bounds, ContentMask, ElementId, Entity, Font, Hsla, MouseMoveEvent, Pixels, Point, SharedString, TestSupportExt as _, TextAlign, Window, canvas, div, point, px, size};

use crate::derive::graph::{Proj, Rect};
use crate::derive::graph_layout::{NAME_LINE, NAME_PX};
use crate::derive::space_sky::{CARD_H, SKY_NAME_PX, SkyPicture, SkyTopic, SkyTopics, Stood, Teach, card_zone, dim_under, fog_bands, holds_sky, keeps_card, lay_out, places};
use crate::frame::Frame;
use crate::kit::graph::{REST_LINK_ALPHA, paint_star, star_hsla, stroke_polyline_partial};
use crate::kit::words::{Role, Words, shape_single_line};
use crate::kit::{glass, keys, reg_fills};
use crate::look::ActiveLook as _;
use crate::motion::moment::Moment;
use crate::motion::{self, Travel, redraw_next_frame};

/// Page prefix of the sky's test ids.
const PAGE: &str = "sky";
/// The line height of a topic's name.
const NAME_LINE_H: f32 = NAME_LINE * SKY_NAME_PX / NAME_PX;

/// What the sky behind a chat is drawn from.
pub(crate) struct SkyView<'a> {
	pub(crate) topics: &'a Arc<SkyTopics>,
	/// The page's size, and how wide the glass stands in its middle this frame.
	pub(crate) page: (f32, f32),
	pub(crate) glass_w: f32,
	pub(crate) space: SharedString,
	pub(crate) frame: Entity<Frame>,
}

/// The layout the sky stands in, and the topics it was laid out from.
struct Laid {
	topics: Arc<SkyTopics>,
	picture: Rc<SkyPicture>,
}

/// What the sky keeps from frame to frame.
#[derive(Default)]
struct SkyState {
	laid: Option<Laid>,
	/// The bands' size at the last frame: a new layout waits for them to come to rest.
	last: Option<(f32, f32)>,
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

/// One frame of the sky: its layout, where its bands and topics stand, and how much of it shows.
struct Drawn {
	picture: Rc<SkyPicture>,
	bands: [Rect; 2],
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
	let bands = fog_bands(view.page, view.glass_w);
	let room = holds_sky(bands[0]);
	let shown = motion::to("sky:shown", if room { 1. } else { 0. }, cx.look().moves.backdrop, Travel::Tone, window, cx).clamp(0., 1.);
	let state = window.use_keyed_state("space-sky", cx, |_, _| SkyState::default());
	let Some(drawn) = this_frame(&view, &state, bands, room, shown, window, cx) else { return (None, None) };
	let origin = Rc::new(Cell::new(Point::<Pixels>::default()));
	let track = tracker(&state, &drawn, &origin);
	let card = card(&view, &state, &drawn, &track, window, cx);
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

/// Lays the sky out anew when its topics changed or its bands came to rest at another size, and
/// works out where each topic stands this frame.
fn this_frame(view: &SkyView<'_>, state: &Entity<SkyState>, bands: [Rect; 2], room: bool, shown: f32, window: &mut Window, cx: &mut App) -> Option<Drawn> {
	let size = (bands[0].x1 - bands[0].x0, bands[0].y1 - bands[0].y0);
	let (laid, last, travel) = {
		let state = state.read(cx);
		(state.laid.as_ref().map(|laid| (laid.topics.clone(), laid.picture.clone())), state.last, state.travel.clone())
	};
	let resting = last == Some(size);
	let other_size = laid.as_ref().is_some_and(|(_, picture)| (picture.band.0 - size.0).abs() > 0.5 || (picture.band.1 - size.1).abs() > 0.5);
	// Each reload of the space's progress brings new topics; only ones that differ are laid out.
	let new_topics = laid.as_ref().is_none_or(|(topics, _)| !Arc::ptr_eq(topics, view.topics) && **topics != **view.topics);
	if other_size && !resting {
		// Laid out once the bands rest: until then the topics stretch with them.
		redraw_next_frame(window);
	}
	let (picture, travel) = match laid {
		Some((_, old)) if room && (new_topics || (other_size && resting)) => {
			let fresh = lay_out(&view.topics.graph, size);
			if fresh == *old {
				(old, travel)
			} else {
				// The topics set out for the new layout from where they stand now.
				let way = on_the_way(travel.as_ref(), window, cx);
				let now = places(&old, &bands, way.as_ref().map(|way| (way.stood.as_ref(), way.at)));
				let stood: Stood = old.topics.iter().map(|topic| topic.id.clone()).zip(now).collect();
				(Rc::new(fresh), Some(SetOut { old, stood: Rc::new(stood), began: Moment::now(cx) }))
			}
		}
		Some((_, old)) => (old, travel),
		None if room => (Rc::new(lay_out(&view.topics.graph, size)), None),
		None => {
			state.update(cx, |state, _| state.last = Some(size));
			return None;
		}
	};
	let way = on_the_way(travel.as_ref(), window, cx).filter(|way| way.at < 1.);
	// The topics are kept once laid out, or when they hold what the laid ones did, so the next
	// frame finds them the same at once.
	let laid = (room || !new_topics).then(|| Laid { topics: view.topics.clone(), picture: picture.clone() });
	let travel = way.is_some().then_some(travel).flatten();
	state.update(cx, |state, _| {
		if laid.is_some() {
			state.laid = laid;
		}
		state.last = Some(size);
		state.travel = travel;
	});
	if picture.topics.is_empty() || shown <= 0. {
		return None;
	}
	let placed = places(&picture, &bands, way.as_ref().map(|way| (way.stood.as_ref(), way.at)));
	let arrive = cx.look().moves.backdrop;
	let alpha = picture
		.topics
		.iter()
		.map(|topic| Moment::first_drawn(ElementId::Name(format!("sky:{}", topic.id).into()), window, cx).at(arrive, Duration::ZERO, Travel::Tone, window, cx) * shown)
		.collect();
	Some(Drawn { picture, bands, placed: Rc::new(placed), alpha, shown, way })
}

/// What the pointer does on the sky: finds the topic not yet learned it is on, and keeps that
/// topic while it stays on its star or its card.
type Track = Rc<dyn Fn(Point<Pixels>, &mut Window, &mut App)>;

fn tracker(state: &Entity<SkyState>, drawn: &Drawn, origin: &Rc<Cell<Point<Pixels>>>) -> Track {
	let (state, picture, placed, bands, origin) = (state.clone(), drawn.picture.clone(), drawn.placed.clone(), drawn.bands, origin.clone());
	Rc::new(move |pointer, window, cx| {
		let at = (f32::from(pointer.x - origin.get().x), f32::from(pointer.y - origin.get().y));
		let now = state.read(cx).hover.clone();
		let kept = now.as_deref().and_then(|id| picture.topics.iter().position(|topic| topic.id == id)).filter(|&i| {
			let (star, topic) = (placed[i], &picture.topics[i]);
			keeps_card(star, topic.r, card_zone(star, topic.r, bands[topic.band]), at)
		});
		let next = if kept.is_some() { now.clone() } else { dim_under(&picture, &placed, at).map(|i| picture.topics[i].id.clone()) };
		if next != now {
			state.update(cx, |state, _| state.hover = next);
			window.refresh();
		}
	})
}

/// The card of the topic not yet learned the pointer is on: its name and `Teach me`, over its star.
fn card(view: &SkyView<'_>, state: &Entity<SkyState>, drawn: &Drawn, track: &Track, window: &mut Window, cx: &mut App) -> Option<AnyElement> {
	let hover = state.read(cx).hover.clone()?;
	let Some(at) = drawn.picture.topics.iter().position(|topic| topic.id == hover && !topic.lit) else {
		state.update(cx, |state, _| state.hover = None);
		return None;
	};
	let topic = &drawn.picture.topics[at];
	let zone = card_zone(drawn.placed[at], topic.r, drawn.bands[topic.band]);
	let zone_w = zone.x1 - zone.x0;
	let opacity = Moment::first_drawn(ElementId::Name(format!("sky-card:{hover}").into()), window, cx).at(cx.look().moves.pop.enter, Duration::ZERO, Travel::Tone, window, cx);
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
	let glass = tokens.glass.panel;
	let body = v_flex()
		.relative()
		.items_center()
		.gap(px(8.))
		.px(px(16.))
		.py(px(12.))
		.max_w(px(zone_w))
		.text_center()
		.child(glass::backdrop(glass))
		.child(Words::new(topic.name.clone(), Role::Ui, tokens.text.one).wraps().named(PAGE, "name"))
		.child(teach);
	let leave = track.clone();
	// The card is its zone's width at most, by its star's side of the zone.
	let above = zone.y1 <= drawn.placed[at].1;
	Some(
		div()
			.id(ElementId::Name("sky:card".into()))
			.absolute()
			.left(px(zone.x0))
			.top(px(zone.y0))
			.w(px(zone_w))
			.h(px(CARD_H))
			.flex()
			.flex_col()
			.items_center()
			.when(above, |zone| zone.justify_end())
			.opacity(opacity)
			.on_hover(move |hovered, window, cx| {
				if !hovered {
					leave(window.mouse_position(), window, cx);
				}
			})
			.child(body)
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
	for (side, band) in drawn.bands.iter().enumerate() {
		if band.x1 - band.x0 < 1. {
			continue;
		}
		let mask = Bounds::new(origin + point(px(band.x0), px(band.y0)), size(px(band.x1 - band.x0), px(band.y1 - band.y0)));
		let leaving = Leaving { old: &old, staying: &staying };
		window.with_content_mask(Some(ContentMask { bounds: mask }), |window| window.paint_layer(|window| paint_band(drawn, (side, *band, origin), (&inks, &leaving), window, cx)));
	}
}

/// The layout the topics are leaving, by topic, and the topics that stay in the new one.
struct Leaving<'a> {
	old: &'a HashMap<&'a str, &'a SkyTopic>,
	staying: &'a HashSet<&'a str>,
}

/// Band `side` of the sky, which stands at `band` this frame.
fn paint_band(drawn: &Drawn, (side, band, origin): (usize, Rect, Point<Pixels>), (inks, leaving): (&Inks<'_>, &Leaving<'_>), window: &mut Window, cx: &mut App) {
	let at = drawn.way.as_ref().map_or(1., |way| way.at);
	// The old links fade out as the topics leave them, and the new ones fade in.
	if let Some(way) = &drawn.way {
		paint_links(&way.old, side, band, (origin, inks.link.opacity(1. - at)), window);
	}
	paint_links(&drawn.picture, side, band, (origin, inks.link.opacity(at)), window);
	for ((topic, &(x, y)), &alpha) in drawn.picture.topics.iter().zip(drawn.placed.iter()).zip(&drawn.alpha) {
		if topic.band != side || alpha <= 0.005 {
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
	for topic in way.old.topics.iter().filter(|topic| topic.band == side && !leaving.staying.contains(topic.id.as_str())) {
		let Some(&(x, y)) = way.stood.get(&topic.id) else { continue };
		let (center, alpha) = (origin + point(px(x), px(y)), drawn.shown * (1. - at));
		paint_stars(topic, center, alpha, window, cx);
		if topic.named {
			paint_name(topic, center, (alpha, inks), window, cx);
		}
	}
}

/// The lines of `picture`'s links in band `side`, which stands at `band` this frame.
fn paint_links(picture: &SkyPicture, side: usize, band: Rect, (origin, ink): (Point<Pixels>, Hsla), window: &mut Window) {
	if ink.a <= 0. {
		return;
	}
	let (laid_w, laid_h) = picture.band;
	let stretch = |(x, y): (f32, f32)| (band.x0 + x * (band.x1 - band.x0) / laid_w.max(1.), band.y0 + y * (band.y1 - band.y0) / laid_h.max(1.));
	for link in picture.links.iter().filter(|link| link.band == side) {
		let pts: Vec<(f32, f32)> = link.pts.iter().map(|&pt| stretch(pt)).collect();
		stroke_polyline_partial(&pts, Proj { k: 1., tx: 0., ty: 0. }, origin, 1., px(1.1), ink, window);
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
