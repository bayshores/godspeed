//! Where the sky's topics stand in the fog around a chat's glass: anywhere in the page but under the
//! glass, each kept a margin clear of the glass and of the page's edges (the top bar's, the
//! sidebar's), so the fog beside, above and below the glass all holds stars. Linked topics stand
//! near each other, few links cross, no link runs over a name or another topic's stars, and names
//! never meet. A topic with no room for its name goes without it, and one with no room at all is
//! not drawn.

use super::graph::Rect;
use super::graph_layout::stable_hash;

/// The fog keeps this far from the page's edges and from the glass.
pub(crate) const EDGE: f32 = 24.;
const GLASS_GAP: f32 = 24.;
/// The fog holds a sky only when one side of the glass is at least this wide, glass to page edge.
pub(crate) const SIDE_LEAST: f32 = 100.;
/// Two topics' stars and names keep this far apart.
const APART: f32 = 16.;
/// A link keeps this far from stars and names it does not join.
const LINK_CLEAR: f32 = 4.;
/// A piece of a link shorter than this, beside the glass, is not drawn.
const PIECE_LEAST: f32 = 10.;
/// About how many places the search weighs for each topic.
const SPOTS: f32 = 1200.;
/// How many of the places that look best by their distances are weighed for their crossings too.
const SHORTLIST: usize = 40;
/// How many times each topic looks for a better place once all stand.
const PASSES: usize = 2;
/// What each fault of a place costs: a link far from its length, a topic crowding another, a
/// link the glass hides part of, a place far from where the Graph page's packing put it, two links
/// crossing, a link over another topic's stars or name, a link over the name of a topic it joins,
/// and a named topic above or below the glass.
const W_LENGTH: f32 = 1.;
const W_HIDDEN: f32 = 1.5;
const W_CROWD: f32 = 1.;
const W_SEED: f32 = 2.;
const W_CROSS: f32 = 4.;
const W_THROUGH: f32 = 8.;
const W_OWN_NAME: f32 = 1.;
const W_STRIP: f32 = 4.;
/// The card under the pointer keeps this far from its star and from the page's edges.
const CARD_GAP: f32 = 6.;
const CARD_EDGE: f32 = 16.;
/// The pointer finds a star this far past its stars' edge.
pub(crate) const HIT_SLOP: f32 = 8.;

type Point = (f32, f32);

/// The page a sky stands in, and the glass in it, each from the page's top left, in whole points.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct SkyRoom {
	pub(crate) page: (f32, f32),
	pub(crate) glass: Vec<Rect>,
}

impl SkyRoom {
	pub(crate) fn new((w, h): (f32, f32), glass: impl IntoIterator<Item = Rect>) -> SkyRoom {
		let glass = glass
			.into_iter()
			.filter(|g| g.x1 - g.x0 >= 1. && g.y1 - g.y0 >= 1.)
			.map(|g| Rect { x0: g.x0.round(), x1: g.x1.round(), y0: g.y0.round(), y1: g.y1.round() })
			.collect();
		SkyRoom { page: (w.round(), h.round()), glass }
	}

	/// The box around all its glass; with none, a point in the page's middle.
	fn pair(&self) -> Rect {
		let (w, h) = self.page;
		let middle = Rect { x0: w / 2., x1: w / 2., y0: h / 2., y1: h / 2. };
		self.glass.iter().copied().reduce(|a, b| Rect { x0: a.x0.min(b.x0), x1: a.x1.max(b.x1), y0: a.y0.min(b.y0), y1: a.y1.max(b.y1) }).unwrap_or(middle)
	}

	/// Whether the fog holds a sky: a side of the glass wide enough, in a page tall enough.
	pub(crate) fn holds_sky(&self) -> bool {
		let pair = self.pair();
		pair.x0.max(self.page.0 - pair.x1) >= SIDE_LEAST && self.page.1 - 2. * EDGE >= SIDE_LEAST
	}

	/// Whether `r` stands in the fog: inside the page's edges and clear of every glass.
	pub(crate) fn fog_holds(&self, r: Rect) -> bool {
		r.x0 >= EDGE && r.y0 >= EDGE && r.x1 <= self.page.0 - EDGE && r.y1 <= self.page.1 - EDGE && !self.glass.iter().any(|g| r.collides(*g, GLASS_GAP, GLASS_GAP))
	}

	fn under_glass(&self, (x, y): Point) -> bool {
		self.glass.iter().any(|g| x > g.x0 - GLASS_GAP && x < g.x1 + GLASS_GAP && y > g.y0 - GLASS_GAP && y < g.y1 + GLASS_GAP)
	}

	/// How long the line from `p` to `q` shows: what the glass hides does not count, so two
	/// topics on the two sides of the glass may be linked.
	fn shown_length(&self, p: Point, q: Point) -> f32 {
		in_fog(self, p, q).iter().map(|(a, z)| (z.0 - a.0).hypot(z.1 - a.1)).sum::<f32>().max((q.0 - p.0).hypot(q.1 - p.1).min(GLASS_GAP * 2.))
	}

	/// About how much of the page the fog takes.
	fn fog_area(&self) -> f32 {
		let (w, h) = (self.page.0 - 2. * EDGE, self.page.1 - 2. * EDGE);
		let glass: f32 = self.glass.iter().map(|g| (g.x1 - g.x0 + 2. * GLASS_GAP).min(w) * (g.y1 - g.y0 + 2. * GLASS_GAP).min(h)).sum();
		(w.max(0.) * h.max(0.) - glass).max(1.)
	}

	/// Where `at`, a point of a sky laid out in this room, stands in room `now`: the fog on each side
	/// of the glass stretched as it stretches across, so a point beside the glass stays beside it as
	/// the glass glides, and the page's height stretched as a whole, so a pair growing taller with
	/// its chat moves no star.
	pub(crate) fn carry(&self, now: &SkyRoom, (x, y): Point) -> Point {
		let (a, b) = (self.pair(), now.pair());
		let x = stretch(x, [0., a.x0, a.x1, self.page.0], [0., b.x0, b.x1, now.page.0]);
		(x, y * now.page.1 / self.page.1.max(1.))
	}
}

/// `v` moved from the three spans between `from`'s marks to the same span between `to`'s.
fn stretch(v: f32, from: [f32; 4], to: [f32; 4]) -> f32 {
	let at = if v < from[1] { 0 } else if v < from[2] { 1 } else { 2 };
	let span = from[at + 1] - from[at];
	if span < 1e-3 {
		return to[at];
	}
	to[at] + (v - from[at]) * (to[at + 1] - to[at]) / span
}

/// A topic to place: how far its stars reach, its name's box when it has one, and where the Graph
/// page's packing put it, as a share of the page's width and height.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Figure {
	pub(crate) r: f32,
	pub(crate) name: Option<NameBox>,
	pub(crate) seed: Point,
}

/// A name's size, and how far under its topic's middle it starts.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct NameBox {
	pub(crate) w: f32,
	pub(crate) h: f32,
	pub(crate) dy: f32,
}

impl NameBox {
	/// The name's box under a topic whose middle is `at`.
	pub(crate) fn at(self, (x, y): Point) -> Rect {
		Rect { x0: x - self.w / 2., x1: x + self.w / 2., y0: y + self.dy, y1: y + self.dy + self.h }
	}
}

/// Where a topic stands, and whether its name shows.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Spot {
	pub(crate) at: Point,
	pub(crate) named: bool,
}

/// The box a topic's stars take around `(x, y)`.
pub(crate) fn stars_box((x, y): Point, r: f32) -> Rect {
	Rect { x0: x - r, x1: x + r, y0: y - r, y1: y + r }
}

/// What a topic at `spot` takes: its stars' box, and its name's while named.
fn takes(figure: &Figure, spot: Spot) -> [Option<Rect>; 2] {
	[Some(stars_box(spot.at, figure.r)), figure.name.filter(|_| spot.named).map(|name| name.at(spot.at))]
}

/// Places `figures` in `room`'s fog, linked by `links` (their indexes): None for one with no room.
pub(crate) fn place(room: &SkyRoom, figures: &[Figure], links: &[(usize, usize)]) -> Vec<Option<Spot>> {
	let n = figures.len();
	if n == 0 || !room.holds_sky() {
		return vec![None; n];
	}
	let mut near: Vec<Vec<usize>> = vec![Vec::new(); n];
	for &(a, z) in links.iter().filter(|(a, z)| a != z && *a < n && *z < n) {
		if !near[a].contains(&z) {
			near[a].push(z);
			near[z].push(a);
		}
	}
	let area = room.fog_area();
	let step = (area / SPOTS).sqrt().max(8.);
	let least = figures.iter().map(|figure| figure.r).fold(f32::INFINITY, f32::min);
	let (w, h) = room.page;
	let (columns, rows) = (((w - 2. * EDGE) / step) as u32, ((h - 2. * EDGE) / step) as u32);
	let spots: Vec<Point> = (0..rows)
		.flat_map(|row| (0..columns).map(move |column| (column, row)))
		.filter_map(|(column, row)| {
			// Each place is moved a little off the grid, the same way every time, so the topics
			// never stand in rows and columns.
			let salt = row * columns + column;
			let x = EDGE + (column as f32 + 0.5 + (stable_hash("x", salt) - 0.5) * 0.7) * step;
			let y = EDGE + (row as f32 + 0.5 + (stable_hash("y", salt) - 0.5) * 0.7) * step;
			room.fog_holds(stars_box((x, y), least)).then(|| (x.round(), y.round()))
		})
		.collect();
	let search = Search { room, figures, near: &near, spots: &spots, length: (area / n as f32).sqrt().clamp(80., 260.), reach: w.hypot(h) };
	// The topics with names first, the larger first, so names find room before small stars fill it.
	let mut order: Vec<usize> = (0..n).collect();
	order.sort_by(|&a, &b| figures[a].name.is_none().cmp(&figures[b].name.is_none()).then(figures[b].r.total_cmp(&figures[a].r)).then(a.cmp(&b)));
	let mut at: Vec<Option<Spot>> = vec![None; n];
	for &i in &order {
		at[i] = search.best(i, &at);
	}
	for _ in 0..PASSES {
		for &i in &order {
			let was = at[i].take();
			at[i] = search.best(i, &at).or(was);
		}
	}
	at
}

struct Search<'a> {
	room: &'a SkyRoom,
	figures: &'a [Figure],
	near: &'a [Vec<usize>],
	spots: &'a [Point],
	/// How long a link would be with the topics spread evenly over the fog.
	length: f32,
	/// The page's diagonal.
	reach: f32,
}

impl Search<'_> {
	/// The best place for topic `i` with the others where `at` has them: named if any place has
	/// room for its name.
	fn best(&self, i: usize, at: &[Option<Spot>]) -> Option<Spot> {
		let figure = &self.figures[i];
		let others: Vec<(usize, [Option<Rect>; 2])> = at.iter().enumerate().filter(|&(k, _)| k != i).filter_map(|(k, spot)| Some((k, takes(&self.figures[k], (*spot)?)))).collect();
		let lines: Vec<(usize, usize, Point, Point)> = at
			.iter()
			.enumerate()
			.filter(|&(a, _)| a != i)
			.filter_map(|(a, spot)| Some((a, (*spot)?.at)))
			.flat_map(|(a, from)| self.near[a].iter().filter(move |&&z| z > a && z != i).filter_map(move |&z| Some((a, z, from, at[z]?.at))))
			.collect();
		for named in [true, false] {
			if named && figure.name.is_none() {
				continue;
			}
			let mut scored: Vec<(f32, Point)> = self
				.spots
				.iter()
				.filter_map(|&p| {
					let parts = takes(figure, Spot { at: p, named });
					let fits = parts.iter().flatten().all(|part| self.room.fog_holds(*part) && !others.iter().any(|(_, theirs)| theirs.iter().flatten().any(|o| part.collides(*o, APART, APART))));
					fits.then(|| (self.near_cost(i, p, at), p))
				})
				.collect();
			if scored.is_empty() {
				continue;
			}
			scored.sort_by(|a, b| a.0.total_cmp(&b.0));
			scored.truncate(SHORTLIST);
			return scored
				.into_iter()
				.map(|(cost, p)| (cost + self.cross_cost(i, Spot { at: p, named }, at, &others, &lines), p))
				.min_by(|a, b| a.0.total_cmp(&b.0))
				.map(|(_, p)| Spot { at: p, named });
		}
		None
	}

	/// What `p` costs topic `i` by its distances: from the topics it links to, from the others, and
	/// from where the Graph page's packing put it.
	fn near_cost(&self, i: usize, p: Point, at: &[Option<Spot>]) -> f32 {
		let far = |q: Point| (p.0 - q.0).hypot(p.1 - q.1);
		let links: f32 = self
			.near[i]
			.iter()
			.filter_map(|&j| at[j])
			.map(|spot| {
				let (shown, whole) = (self.room.shown_length(p, spot.at), far(spot.at));
				let hidden = if whole - shown > GLASS_GAP { W_HIDDEN } else { 0. };
				W_LENGTH * ((shown - self.length) / self.length).powi(2) + hidden
			})
			.sum();
		// Every other topic pushes, the nearer the harder, so the topics spread over all the fog.
		let crowd: f32 = at.iter().enumerate().filter(|&(k, _)| k != i).filter_map(|(_, spot)| *spot).map(|spot| W_CROWD * (self.length / far(spot.at).max(1.)).powi(2)).sum();
		let seed = self.figures[i].seed;
		let seed = (seed.0 * self.room.page.0, seed.1 * self.room.page.1);
		// A named topic keeps beside the glass, and leaves the fog above and below it to small stars.
		let pair = self.room.pair();
		let strip = self.figures[i].name.is_some() && p.0 > pair.x0 && p.0 < pair.x1 && (p.1 < pair.y0 || p.1 > pair.y1);
		links + crowd + W_SEED * (far(seed) / self.reach).powi(2) + if strip { W_STRIP } else { 0. }
	}

	/// What `spot` costs topic `i` by its links: each crossing of another link where it shows, each
	/// run over a topic's stars or name, and each run over a name of the topics it joins.
	fn cross_cost(&self, i: usize, spot: Spot, at: &[Option<Spot>], others: &[(usize, [Option<Rect>; 2])], lines: &[(usize, usize, Point, Point)]) -> f32 {
		let own = takes(&self.figures[i], spot);
		let mut cost = 0.;
		for &j in &self.near[i] {
			let Some(to) = at[j] else { continue };
			let line = (spot.at, to.at);
			for &(.., from, end) in lines.iter().filter(|&&(a, z, ..)| a != j && z != j) {
				if crossing(line, (from, end)).is_some_and(|x| !self.room.under_glass(x)) {
					cost += W_CROSS;
				}
			}
			for (k, theirs) in others {
				if *k == j {
					cost += if theirs[1].is_some_and(|name| runs_over(line, name)) { W_OWN_NAME } else { 0. };
				} else {
					cost += theirs.iter().flatten().filter(|part| runs_over(line, **part)).count() as f32 * W_THROUGH;
				}
			}
			if own[1].is_some_and(|name| runs_over(line, name)) {
				cost += W_OWN_NAME;
			}
		}
		for &(.., from, end) in lines {
			cost += own.iter().flatten().filter(|part| runs_over((from, end), **part)).count() as f32 * W_THROUGH;
		}
		cost
	}
}

/// Where the lines `a` and `b` cross, if they do.
fn crossing((p, q): (Point, Point), (r, s): (Point, Point)) -> Option<Point> {
	let (d1, d2) = ((q.0 - p.0, q.1 - p.1), (s.0 - r.0, s.1 - r.1));
	let den = d1.0 * d2.1 - d1.1 * d2.0;
	if den.abs() < 1e-6 {
		return None;
	}
	let t = ((r.0 - p.0) * d2.1 - (r.1 - p.1) * d2.0) / den;
	let u = ((r.0 - p.0) * d1.1 - (r.1 - p.1) * d1.0) / den;
	((0.001..0.999).contains(&t) && (0.001..0.999).contains(&u)).then_some((p.0 + d1.0 * t, p.1 + d1.1 * t))
}

/// Whether the line runs over `bounds`, kept `LINK_CLEAR` around.
pub(crate) fn runs_over((p, q): (Point, Point), bounds: Rect) -> bool {
	let wide = Rect { x0: bounds.x0 - LINK_CLEAR, x1: bounds.x1 + LINK_CLEAR, y0: bounds.y0 - LINK_CLEAR, y1: bounds.y1 + LINK_CLEAR };
	inside_share(p, (q.0 - p.0, q.1 - p.1), wide).is_some()
}

/// The shares of the way from `at` along `way` where the line enters and leaves `bounds`, if it
/// crosses it.
pub(crate) fn inside_share(at: Point, way: Point, bounds: Rect) -> Option<(f32, f32)> {
	let mut span = (0f32, 1f32);
	for (from, step, low, high) in [(at.0, way.0, bounds.x0, bounds.x1), (at.1, way.1, bounds.y0, bounds.y1)] {
		if step.abs() < 1e-4 {
			if from < low || from > high {
				return None;
			}
			continue;
		}
		let (t0, t1) = ((low - from) / step, (high - from) / step);
		span = (span.0.max(t0.min(t1)), span.1.min(t0.max(t1)));
	}
	(span.0 < span.1).then_some(span)
}

/// The pieces of the line from `p` to `q` that show in the fog: what the glass hides is left out,
/// so a link between the two sides of the glass seems to pass behind it.
pub(crate) fn in_fog(room: &SkyRoom, p: Point, q: Point) -> Vec<(Point, Point)> {
	let way = (q.0 - p.0, q.1 - p.1);
	let mut hidden: Vec<(f32, f32)> = room
		.glass
		.iter()
		.filter_map(|g| inside_share(p, way, Rect { x0: g.x0 - GLASS_GAP, x1: g.x1 + GLASS_GAP, y0: g.y0 - GLASS_GAP, y1: g.y1 + GLASS_GAP }))
		.collect();
	hidden.sort_by(|a, b| a.0.total_cmp(&b.0));
	let length = way.0.hypot(way.1).max(1e-3);
	let mut pieces = Vec::new();
	let mut from = 0f32;
	for (enter, leave) in hidden.into_iter().chain([(1., 1.)]) {
		if (enter - from) * length >= PIECE_LEAST {
			pieces.push(((p.0 + way.0 * from, p.1 + way.1 * from), (p.0 + way.0 * enter, p.1 + way.1 * enter)));
		}
		from = from.max(leave);
	}
	pieces
}

/// Where the card of the star at `star`, reaching `r`, stands, `size` big: over the star, or else
/// under, right or left of it, wherever it covers the least of the glass, the parts of other
/// topics (`taken`) and the link pieces (`pieces`), and always inside the page's edges.
pub(crate) fn card_zone(star: Point, r: f32, (w, h): (f32, f32), room: &SkyRoom, taken: &[Rect], pieces: &[(Point, Point)]) -> Rect {
	let (x, y) = star;
	let reach = r + CARD_GAP;
	let (page_w, page_h) = room.page;
	let fit = |x0: f32, y0: f32| {
		let x0 = x0.clamp(CARD_EDGE, (page_w - CARD_EDGE - w).max(CARD_EDGE));
		let y0 = y0.clamp(CARD_EDGE, (page_h - CARD_EDGE - h).max(CARD_EDGE));
		Rect { x0, x1: x0 + w, y0, y1: y0 + h }
	};
	let ways = [fit(x - w / 2., y - reach - h), fit(x - w / 2., y + reach), fit(x + reach, y - h / 2.), fit(x - reach - w, y - h / 2.)];
	// The card hides the links under it, so a link there costs least, less than leaving the place
	// over the star.
	let cost = |zone: Rect, way: f32| {
		let own = if zone.collides(stars_box(star, r), 0., 0.) { 100. } else { 0. };
		let glass = if room.glass.iter().any(|g| zone.collides(*g, 0., 0.)) { 50. } else { 0. };
		let parts = taken.iter().filter(|part| zone.collides(**part, 0., 0.)).count() as f32 * 10.;
		let links = pieces.iter().filter(|piece| runs_over(**piece, zone)).count() as f32 * 0.25;
		own + glass + parts + links + way
	};
	ways.into_iter().zip([0., 0.5, 1.5, 1.5]).map(|(zone, way)| (cost(zone, way), zone)).min_by(|a, b| a.0.total_cmp(&b.0)).map_or(ways[0], |(_, zone)| zone)
}

/// Whether the pointer `(x, y)` is still on the star at `star` reaching `r`, or on its card.
pub(crate) fn keeps_card(star: Point, r: f32, zone: Rect, (x, y): Point) -> bool {
	(x - star.0).hypot(y - star.1) <= r + HIT_SLOP || zone.collides(Rect { x0: x, x1: x, y0: y, y1: y }, CARD_GAP, CARD_GAP)
}

#[cfg(test)]
mod tests {
	use super::*;

	/// A 1440 by 852 page with the chat's column, 724 wide, in its middle.
	fn chat_room() -> SkyRoom {
		SkyRoom::new((1440., 852.), [Rect { x0: 358., x1: 1082., y0: 12., y1: 840. }])
	}

	#[test]
	fn the_fog_holds_a_sky_only_with_room_beside_the_glass() {
		assert!(chat_room().holds_sky());
		// The chat and its right column at 1250 leave 71 points on each side.
		let pair = SkyRoom::new((1250., 852.), [Rect { x0: 71., x1: 795., y0: 12., y1: 840. }, Rect { x0: 811., x1: 1179., y0: 12., y1: 500. }]);
		assert!(!pair.holds_sky());
		let room = chat_room();
		assert!(room.fog_holds(Rect { x0: 100., x1: 200., y0: 100., y1: 200. }));
		assert!(!room.fog_holds(Rect { x0: 300., x1: 340., y0: 100., y1: 200. }), "a part too near the glass is in the fog");
		assert!(!room.fog_holds(Rect { x0: 10., x1: 60., y0: 100., y1: 200. }), "a part too near the page's edge is in the fog");
	}

	#[test]
	fn a_point_in_the_fog_is_carried_with_the_glass_as_it_glides() {
		let from = chat_room();
		let to = SkyRoom::new((1640., 852.), [Rect { x0: 458., x1: 1182., y0: 12., y1: 840. }]);
		assert_eq!(from.carry(&to, (179., 400.)), (229., 400.), "a point halfway across the left side stays halfway");
		assert_eq!(from.carry(&to, (1082., 400.)), (1182., 400.), "the glass's edge stays its edge");
		assert_eq!(from.carry(&from, (1300., 30.)), (1300., 30.));
	}

	#[test]
	fn a_link_behind_the_glass_shows_only_its_pieces_in_the_fog() {
		let room = chat_room();
		let pieces = in_fog(&room, (200., 400.), (1240., 400.));
		assert_eq!(pieces, vec![((200., 400.), (334., 400.)), ((1106., 400.), (1240., 400.))]);
		assert_eq!(in_fog(&room, (100., 100.), (200., 300.)).len(), 1);
		assert!(in_fog(&room, (340., 400.), (1100., 400.)).is_empty(), "the pieces shorter than the least are drawn");
	}

	#[test]
	fn the_card_stands_over_its_star_unless_something_is_there() {
		let room = chat_room();
		let zone = card_zone((200., 400.), 6., (140., 96.), &room, &[], &[]);
		assert_eq!((zone.x0, zone.y1), (130., 400. - 6. - CARD_GAP));
		// Another topic's name over the star sends the card under it.
		let taken = [Rect { x0: 150., x1: 250., y0: 330., y1: 360. }];
		assert!(card_zone((200., 400.), 6., (140., 96.), &room, &taken, &[]).y0 > 400.);
		// A star by the page's top keeps its card inside the page and off its star.
		let zone = card_zone((200., 40.), 6., (140., 96.), &room, &[], &[]);
		assert!(zone.y0 >= CARD_EDGE && !zone.collides(stars_box((200., 40.), 6.), 0., 0.));
		// A star by the glass keeps its card off the glass.
		let zone = card_zone((320., 400.), 6., (140., 96.), &room, &[], &[]);
		assert!(!zone.collides(room.glass[0], 0., 0.), "the card stands over the glass at {zone:?}");
		// The pointer keeps the card on its star and on the card, and loses it elsewhere.
		let zone = card_zone((200., 400.), 6., (140., 96.), &room, &[], &[]);
		assert!(keeps_card((200., 400.), 6., zone, (200., 390.)) && keeps_card((200., 400.), 6., zone, (160., 330.)));
		assert!(!keeps_card((200., 400.), 6., zone, (400., 400.)));
	}
}
