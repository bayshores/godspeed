//! Where the sky's topics stand in the fog around a chat's glass: anywhere in the page but under the
//! glass, each kept a margin clear of the glass and of the page's edges (the top bar's, the
//! sidebar's), so the fog beside, above and below the glass all holds stars. Linked topics stand
//! near each other, few links cross, no link runs over a name or another topic's stars, and names
//! never meet. Each stretch of fog holds stars by its size, and names only as many as it has room
//! for, so a narrow side never stacks them in a column. A learned topic whose name does not fit is
//! left out on a side that already holds named topics, and draws its stars without a name only in
//! a side too tight for any name at all; one with no room at all is not drawn, and a link the
//! glass only clips is not drawn either.

use super::graph::Rect;
use super::graph_layout::stable_hash;

/// The fog keeps this far from the page's edges and from the glass.
pub(crate) const EDGE: f32 = 24.;
const GLASS_GAP: f32 = 24.;
/// Horizontal margin kept by a wrapped topic name inside a narrow side band (under `NARROW_BAND`
/// wide, such as beside an open sidebar at 1440) while its stars still keep full `EDGE`/`GLASS_GAP`.
const NAME_EDGE: f32 = 12.;
const NARROW_BAND: f32 = 150.;
/// The fog holds a sky only when one side of the glass is at least this wide, glass to page edge.
pub(crate) const SIDE_LEAST: f32 = 100.;
/// Two topics' stars and names keep this far apart.
const APART: f32 = 16.;
/// A link keeps this far from stars and names it does not join.
pub(crate) const LINK_CLEAR: f32 = 4.;
/// A piece of a link shorter than this, beside the glass, is not drawn.
const PIECE_LEAST: f32 = 10.;
/// About how many places the search weighs for each topic.
const SPOTS: f32 = 1200.;
/// How many of the places that look best by their distances are weighed for their crossings too.
const SHORTLIST: usize = 60;
/// How many times each topic looks for a better place once all stand.
const PASSES: usize = 3;
/// A link passing behind the glass runs under it at least this far, or the glass only clips it.
const CLIP_LEAST: f32 = 2. * GLASS_GAP;
/// A stretch of fog names one topic for each this many square points of places in it, and at
/// least one.
const NAMED_ROOM: f32 = 45_000.;
/// A side of the glass is cut into at most this many stretches.
const SIDE_ROWS: usize = 3;
/// A stretch of fog whose share of the topics is at least this much of one holds one.
const ONE_LEAST: f32 = 0.3;
/// What each fault of a place costs: a link far from its length, a topic crowding another, a
/// link the glass hides part of, a link the glass clips, a place far from where the Graph page's
/// packing put it, two links crossing, a link over another topic's stars or name, a link over the
/// name of a topic it joins, and a named topic above or below the glass.
const W_LENGTH: f32 = 1.;
const W_HIDDEN: f32 = 6.;
const W_CLIPPED: f32 = 8.;
const W_CROWD: f32 = 1.;
const W_SEED: f32 = 2.;
const W_CROSS: f32 = 20.;
const W_THROUGH: f32 = 8.;
const W_OWN_NAME: f32 = 1.;
const W_STRIP: f32 = 4.;
/// Quiet gap between a hovered star and its minimal floating topic name.
const HOVER_GAP: f32 = 8.;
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

	/// Usable horizontal width for a quiet hover topic name inside the fog band `star` stands in,
	/// keeping `NAME_EDGE` clear of both the page edge and the glass.
	pub(crate) fn hover_band_width(&self, star: Point) -> f32 {
		let pair = self.pair();
		let band = if star.0 < pair.x0 {
			pair.x0 - 2. * NAME_EDGE
		} else if star.0 > pair.x1 {
			self.page.0 - pair.x1 - 2. * NAME_EDGE
		} else {
			self.page.0 - 2. * EDGE
		};
		band.max(40.)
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

	/// Whether a topic's name box `r` stands cleanly in the fog: full `EDGE` and `GLASS_GAP`
	/// vertically and on wide sides, relaxing horizontally to `NAME_EDGE` only inside a narrow
	/// side band (under `NARROW_BAND` wide) so two-line wrapped names fit on both sides without
	/// touching the glass or edges.
	pub(crate) fn name_holds(&self, r: Rect) -> bool {
		if r.y0 < EDGE || r.y1 > self.page.1 - EDGE {
			return false;
		}
		let pair = self.pair();
		let band_w = if r.x1 <= pair.x0 {
			pair.x0
		} else if r.x0 >= pair.x1 {
			self.page.0 - pair.x1
		} else {
			NARROW_BAND
		};
		let pad_x = if band_w < NARROW_BAND { NAME_EDGE } else { EDGE };
		r.x0 >= pad_x && r.x1 <= self.page.0 - pad_x && !self.glass.iter().any(|g| r.collides(*g, pad_x, GLASS_GAP))
	}

	/// Whether the glass only clips the line from `p` to `q`: the line passes its margin but runs
	/// under the glass itself less than `CLIP_LEAST`, so its pieces would end in open fog.
	pub(crate) fn clips(&self, p: Point, q: Point) -> bool {
		let way = (q.0 - p.0, q.1 - p.1);
		let length = way.0.hypot(way.1);
		self.glass.iter().any(|g| inside_share(p, way, around(*g)).is_some() && inside_share(p, way, *g).is_none_or(|(enter, leave)| (leave - enter) * length < CLIP_LEAST))
	}

	fn under_glass(&self, (x, y): Point) -> bool {
		self.glass.iter().map(|g| around(*g)).any(|g| x > g.x0 && x < g.x1 && y > g.y0 && y < g.y1)
	}

	/// How long the line from `p` to `q` shows: what the glass hides does not count, so two
	/// topics on the two sides of the glass may be linked.
	fn shown_length(&self, p: Point, q: Point) -> f32 {
		in_fog(self, p, q).iter().map(|(a, z)| (z.0 - a.0).hypot(z.1 - a.1)).sum::<f32>().max((q.0 - p.0).hypot(q.1 - p.1).min(GLASS_GAP * 2.))
	}

	/// The places in the fog for stars reaching `least`, about `SPOTS` of them, and how far apart
	/// they are. Narrow bands beside the glass also get a centerline of places, so a topic whose
	/// stars or name only fit near a band's middle is never missed by grid jitter.
	fn spots(&self, least: f32) -> (f32, Vec<Point>) {
		let step = (self.fog_area() / SPOTS).sqrt().max(8.);
		let (w, h) = self.page;
		let (columns, rows) = (((w - 2. * EDGE) / step) as u32, ((h - 2. * EDGE) / step) as u32);
		let mut spots: Vec<Point> = (0..rows)
			.flat_map(|row| (0..columns).map(move |column| (column, row)))
			.filter_map(|(column, row)| {
				// Each place is moved a little off the grid, the same way every time, so the topics
				// never stand in rows and columns.
				let salt = row * columns + column;
				let x = EDGE + (column as f32 + 0.5 + (stable_hash("x", salt) - 0.5) * 0.7) * step;
				let y = EDGE + (row as f32 + 0.5 + (stable_hash("y", salt) - 0.5) * 0.7) * step;
				self.fog_holds(stars_box((x, y), least)).then(|| (x.round(), y.round()))
			})
			.collect();
		let pair = self.pair();
		for (lo, hi) in [(EDGE, pair.x0 - GLASS_GAP), (pair.x1 + GLASS_GAP, w - EDGE)] {
			if hi > lo && hi - lo < 180. {
				let mid = ((lo + hi) / 2.).round();
				for row in 0..rows {
					let y = (EDGE + (row as f32 + 0.5) * step).round();
					if self.fog_holds(stars_box((mid, y), least)) {
						spots.push((mid, y));
					}
				}
			}
		}
		(step, spots)
	}

	/// Whether a stretch of the fog that topics standing at `at`, their stars reaching at least
	/// `least`, would be laid out to hold holds none of them: the fog grew there since they were
	/// placed.
	pub(crate) fn leaves_bare(&self, at: &[Point], least: f32) -> bool {
		let stretches = Stretches::of(self);
		let holds = stretches.allot(&stretches.places(&self.spots(least).1), at.len(), true);
		let held = stretches.places(at);
		holds.iter().zip(&held).any(|(&holds, &held)| holds > 0 && held == 0)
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

/// The glass `g` with its margin.
fn around(g: Rect) -> Rect {
	Rect { x0: g.x0 - GLASS_GAP, x1: g.x1 + GLASS_GAP, y0: g.y0 - GLASS_GAP, y1: g.y1 + GLASS_GAP }
}

/// The stretches of fog in a room: each side of the glass, cut across into stretches about as tall
/// as the side is wide (at most `SIDE_ROWS`), and between the sides each cell the glass's edges
/// cut, as above and below the glass or under a short right column.
struct Stretches {
	pair: Rect,
	page_h: f32,
	/// How many stretches each side is cut into, left and right.
	rows: [usize; 2],
	xs: Vec<f32>,
	ys: Vec<f32>,
}

impl Stretches {
	fn of(room: &SkyRoom) -> Stretches {
		let cuts = |edges: &dyn Fn(&Rect) -> [f32; 2]| {
			let mut cuts: Vec<f32> = room.glass.iter().flat_map(edges).collect();
			cuts.sort_by(f32::total_cmp);
			cuts
		};
		let (pair, (w, h)) = (room.pair(), room.page);
		let rows = |wide: f32| ((h / wide.max(1.)).round() as usize).clamp(1, SIDE_ROWS);
		Stretches { pair, page_h: h, rows: [rows(pair.x0), rows(w - pair.x1)], xs: cuts(&|g| [g.x0, g.x1]), ys: cuts(&|g| [g.y0, g.y1]) }
	}

	fn count(&self) -> usize {
		self.rows[0] + self.rows[1] + (self.xs.len() + 1) * (self.ys.len() + 1)
	}

	/// How many of `points` each stretch holds.
	fn places(&self, points: &[Point]) -> Vec<usize> {
		let mut places = vec![0usize; self.count()];
		for &p in points {
			places[self.at(p)] += 1;
		}
		places
	}

	/// How many of `points` each stretch holds for named topics, leaving the narrow strips above
	/// and below a floating pair to small stars.
	fn named_places(&self, points: &[Point]) -> Vec<usize> {
		let mut places = vec![0usize; self.count()];
		for &p in points {
			let strip = p.0 >= self.pair.x0 && p.0 <= self.pair.x1 && (p.1 < self.pair.y0 || p.1 > self.pair.y1);
			if !strip {
				places[self.at(p)] += 1;
			}
		}
		places
	}

	/// How many of `n` topics each stretch holds by its `places`: each side of the glass, and each
	/// cell between them, its share (`allot`), shared out in turn among a side's stretches. When
	/// `fill_small` holds, every stretch large enough for `ONE_LEAST` of a topic gets at least one.
	fn allot(&self, places: &[usize], n: usize, fill_small: bool) -> Vec<usize> {
		let mut by_side = vec![0usize; places.len()];
		for (stretch, &count) in places.iter().enumerate() {
			by_side[self.side_of(stretch)] += count;
		}
		let side_holds = allot(&by_side, n, fill_small);
		let mut holds = vec![0usize; places.len()];
		for (side, &side_holds) in side_holds.iter().enumerate().filter(|&(_, &held)| held > 0) {
			let on: Vec<usize> = (0..places.len()).filter(|&stretch| self.side_of(stretch) == side).collect();
			for (stretch, held) in on.iter().zip(allot(&on.iter().map(|&stretch| places[stretch]).collect::<Vec<_>>(), side_holds, fill_small)) {
				holds[*stretch] = held;
			}
		}
		holds
	}

	/// The side of the glass the stretch is part of, by its first stretch, or for a cell between
	/// the sides, the cell itself.
	fn side_of(&self, stretch: usize) -> usize {
		if stretch < self.rows[0] {
			0
		} else if stretch < self.rows[0] + self.rows[1] {
			self.rows[0]
		} else {
			stretch
		}
	}

	/// The stretch the point `(x, y)` stands in.
	fn at(&self, (x, y): Point) -> usize {
		let row = |rows: usize| ((y / self.page_h.max(1.) * rows as f32) as usize).min(rows - 1);
		if x < self.pair.x0 {
			return row(self.rows[0]);
		}
		if x > self.pair.x1 {
			return self.rows[0] + row(self.rows[1]);
		}
		let past = |cuts: &[f32], v: f32| cuts.iter().filter(|&&cut| cut <= v).count();
		self.rows[0] + self.rows[1] + past(&self.xs, x) * (self.ys.len() + 1) + past(&self.ys, y)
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

/// A topic to place: how far its stars reach, its name's box when it has one, its placement
/// priority (higher places first so the active lesson topic keeps a named spot even in narrow
/// fog bands), and where the Graph page's packing put it, as a share of the page's width and height.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Figure {
	pub(crate) r: f32,
	pub(crate) name: Option<NameBox>,
	pub(crate) priority: u8,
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
	let least = figures.iter().map(|figure| figure.r).fold(f32::INFINITY, f32::min);
	let (step, spots) = room.spots(least);
	let (w, h) = room.page;
	// Each stretch of fog holds its share of the topics by its places, and names as many as its
	// places have room for.
	let stretches = Stretches::of(room);
	let places = stretches.places(&spots);
	let holds = stretches.allot(&places, n, true);
	let named_places = stretches.named_places(&spots);
	let named_holds = stretches.allot(&named_places, figures.iter().filter(|figure| figure.name.is_some()).count(), false);
	let mut named_room = vec![0usize; places.len()];
	for (stretch, &count) in named_places.iter().enumerate() {
		named_room[stretches.side_of(stretch)] += count;
	}
	let names = named_room.iter().map(|&count| if count == 0 { 0 } else { ((count as f32 * step * step / NAMED_ROOM).round() as usize).max(1) }).collect();
	let search = Search { room, figures, near: &near, spots: &spots, stretches, holds, named_holds, names, length: (area / n as f32).sqrt().clamp(80., 260.), reach: w.hypot(h) };
	// Higher-priority topics (currently learning, then done/studied) place first, then larger
	// figures, so active topics keep room and their names before dim stars fill the fog.
	let mut order: Vec<usize> = (0..n).collect();
	order.sort_by(|&a, &b| {
		figures[b]
			.priority
			.cmp(&figures[a].priority)
			.then(figures[a].name.is_none().cmp(&figures[b].name.is_none()))
			.then(figures[b].r.total_cmp(&figures[a].r))
			.then(a.cmp(&b))
	});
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
	stretches: Stretches,
	/// How many topics each stretch holds, and how many of them named.
	holds: Vec<usize>,
	named_holds: Vec<usize>,
	/// How many named topics each side, or each cell between them, has room for.
	names: Vec<usize>,
	/// How long a link would be with the topics spread evenly over the fog.
	length: f32,
	/// The page's diagonal.
	reach: f32,
}

impl Search<'_> {
	/// The best place for topic `i` with the others where `at` has them: named if any stretch has
	/// room for its name, else its stars without a name, preferring stretches still short of what
	/// they hold; none where no stretch has room at all.
	fn best(&self, i: usize, at: &[Option<Spot>]) -> Option<Spot> {
		let figure = &self.figures[i];
		let (mut held, mut names, mut names_with) = (vec![0usize; self.holds.len()], vec![0usize; self.holds.len()], vec![0usize; self.holds.len()]);
		for spot in at.iter().enumerate().filter(|&(k, _)| k != i).filter_map(|(_, spot)| *spot) {
			let stretch = self.stretches.at(spot.at);
			held[stretch] += 1;
			names[stretch] += usize::from(spot.named);
			names_with[self.stretches.side_of(stretch)] += usize::from(spot.named);
		}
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
			// A learned topic whose name does not fit stays out of a side that already holds named
			// topics (so narrow bands show fewer named topics rather than unnamed clusters beside
			// them), and falls back to stars alone only in a side too tight for any name at all.
			let unnamed_lit = !named && figure.name.is_some();
			let fits = |p: &&Point| {
				let side = self.stretches.side_of(self.stretches.at(**p));
				let [stars, name] = takes(figure, Spot { at: **p, named });
				let holds = stars.is_none_or(|r| self.room.fog_holds(r)) && name.is_none_or(|r| self.room.name_holds(r));
				let clear = [stars, name].into_iter().flatten().all(|part| !others.iter().any(|(_, theirs)| theirs.iter().flatten().any(|o| part.collides(*o, APART, APART))));
				(!named || names_with[side] < self.names[side]) && (!unnamed_lit || names_with[side] == 0) && holds && clear
			};
			let room: Vec<Point> = self.spots.iter().filter(fits).copied().collect();
			if room.is_empty() {
				continue;
			}
			let short = |stretch: usize| held[stretch] < self.holds[stretch] && (!named || names[stretch] < self.named_holds[stretch]);
			let short: Vec<Point> = room.iter().filter(|p| short(self.stretches.at(**p))).copied().collect();
			let mut scored: Vec<(f32, Point)> = if short.is_empty() { room } else { short }.into_iter().map(|p| (self.near_cost(i, p, at), p)).collect();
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
				let clipped = if self.room.clips(p, spot.at) { W_CLIPPED } else { 0. };
				W_LENGTH * ((shown - self.length) / self.length).powi(2) + hidden + clipped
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

/// How many of `n` topics each stretch holds by its `places`: its share, largest remainders first;
/// when `fill_small` holds, one in each stretch whose share is at least `ONE_LEAST` of one, taken
/// from the stretch holding most.
fn allot(places: &[usize], n: usize, fill_small: bool) -> Vec<usize> {
	let all = places.iter().sum::<usize>();
	if all == 0 {
		return vec![0; places.len()];
	}
	let shares: Vec<f32> = places.iter().map(|&count| n as f32 * count as f32 / all as f32).collect();
	let mut holds: Vec<usize> = shares.iter().map(|share| share.floor() as usize).collect();
	let mut by_rest: Vec<usize> = (0..shares.len()).collect();
	by_rest.sort_by(|&a, &b| (shares[b] - shares[b].floor()).total_cmp(&(shares[a] - shares[a].floor())));
	for &at in by_rest.iter().take(n.saturating_sub(holds.iter().sum())) {
		holds[at] += 1;
	}
	if fill_small {
		for at in 0..shares.len() {
			if holds[at] == 0 && shares[at] >= ONE_LEAST {
				let most = (0..holds.len()).max_by_key(|&k| holds[k]).unwrap_or(at);
				if holds[most] > 1 {
					holds[most] -= 1;
					holds[at] = 1;
				}
			}
		}
	}
	holds
}

/// Where the lines `a` and `b` cross, if they do.
pub(crate) fn crossing((p, q): (Point, Point), (r, s): (Point, Point)) -> Option<Point> {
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
		.filter_map(|g| inside_share(p, way, around(*g)))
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

/// Top-left `(x, y)` for a quiet hover topic name of size `(w, h)` beside the star at `star`
/// reaching `r`: prefers directly under the star (matching lit topic names), else over, right, or
/// left, keeping inside the page's edges and completely off every glass panel and other topic parts.
pub(crate) fn hover_name_pos(star: Point, r: f32, (w, h): (f32, f32), room: &SkyRoom, taken: &[Rect]) -> Point {
	let (x, y) = star;
	let reach = r + HOVER_GAP;
	let (page_w, page_h) = room.page;
	let pair = room.pair();
	// Keep the label strictly clear of the chat and Study Plan glass first, yielding outer page
	// margin in tight side bands before ever crossing onto the glass.
	let (min_x, max_x) = if x < pair.x0 {
		if w <= pair.x0 - 2. * NAME_EDGE {
			(NAME_EDGE, pair.x0 - NAME_EDGE - w)
		} else {
			let hi = (pair.x0 - 4. - w).max(2.);
			(NAME_EDGE.min(hi), hi)
		}
	} else if x > pair.x1 {
		if w <= page_w - pair.x1 - 2. * NAME_EDGE {
			(pair.x1 + NAME_EDGE, page_w - NAME_EDGE - w)
		} else {
			let lo = (pair.x1 + 4.).min((page_w - 2. - w).max(pair.x1 + 4.));
			(lo, (page_w - NAME_EDGE - w).max(lo))
		}
	} else {
		(NAME_EDGE, (page_w - NAME_EDGE - w).max(NAME_EDGE))
	};
	let (min_y, max_y) = (EDGE, (page_h - EDGE - h).max(EDGE));
	let fit = |x0: f32, y0: f32| {
		let (to_x, to_y) = (x0.clamp(min_x, max_x), y0.clamp(min_y, max_y));
		(Rect { x0: to_x, x1: to_x + w, y0: to_y, y1: to_y + h }, (to_x - x0).hypot(to_y - y0))
	};
	let ways = [fit(x - w / 2., y + reach), fit(x - w / 2., y - reach - h), fit(x + reach, y - h / 2.), fit(x - reach - w, y - h / 2.)];
	let cost = |(zone, moved): (Rect, f32), way: f32| {
		let own = if zone.collides(stars_box(star, r), 2., 2.) { 100. } else { 0. };
		let glass = if room.glass.iter().any(|g| zone.collides(*g, NAME_EDGE, NAME_EDGE)) { 80. } else { 0. };
		let parts = taken.iter().filter(|part| zone.collides(**part, 8., 6.)).count() as f32 * 30.;
		own + glass + parts + way + 2. * moved / w.max(1.)
	};
	let best = ways.into_iter().zip([0., 0.5, 1.5, 1.5]).map(|(zone, way)| (cost(zone, way), zone.0)).min_by(|a, b| a.0.total_cmp(&b.0)).map_or(ways[0].0, |(_, zone)| zone);
	(best.x0, best.y0)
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
	fn a_link_the_glass_only_clips_is_told_from_one_passing_behind_it() {
		let room = chat_room();
		assert!(room.clips((300., 800.), (420., 880.)), "a link over the glass's corner");
		assert!(!room.clips((200., 400.), (1240., 400.)), "a link behind the whole chat");
		assert!(!room.clips((100., 100.), (200., 300.)), "a link in open fog");
	}

	#[test]
	fn each_stretch_holds_its_share_and_one_large_enough_holds_one() {
		assert_eq!(allot(&[500, 500, 40, 33], 12, true), vec![5, 5, 1, 1]);
		assert_eq!(allot(&[500, 500, 20], 12, true), vec![6, 6, 0], "a stretch too small for a share of a topic holds none");
		assert_eq!(allot(&[500, 500, 40, 33], 12, false), vec![6, 6, 0, 0], "named shares do not steal from the sides");
		assert_eq!(allot(&[500, 500], 0, true), vec![0, 0]);
		// The fog under a short right column is its own stretch, apart from the sides.
		let room = SkyRoom::new((1440., 852.), [Rect { x0: 166., x1: 890., y0: 12., y1: 840. }, Rect { x0: 906., x1: 1274., y0: 12., y1: 400. }]);
		let stretches = Stretches::of(&room);
		let (left, right, under) = (stretches.at((80., 600.)), stretches.at((1360., 600.)), stretches.at((1000., 600.)));
		assert!(left != right && under != left && under != right && under == stretches.at((1200., 800.)));
	}

	#[test]
	fn the_hover_name_stays_beside_its_star_and_off_the_glass() {
		let room = chat_room();
		let (w, h) = (140., 24.);
		// Prefers directly under the star when open.
		let (x, y) = hover_name_pos((200., 400.), 6., (w, h), &room, &[]);
		assert_eq!((x, y), (130., 400. + 6. + HOVER_GAP));
		// Another topic's label under the star moves the hover name over the star.
		let taken = [Rect { x0: 150., x1: 250., y0: 410., y1: 440. }];
		let (_, y_over) = hover_name_pos((200., 400.), 6., (w, h), &room, &taken);
		assert!(y_over + h < 400., "hover name stayed over another label at {y_over}");
		// A star near the bottom edge moves the hover name above the star, inside the page.
		let (_, y_bot) = hover_name_pos((200., 815.), 6., (w, h), &room, &[]);
		assert!(y_bot + h <= room.page.1 - EDGE && y_bot + h < 815.);
		// A star near the glass keeps the hover name completely clear of the glass.
		let (x_glass, y_glass) = hover_name_pos((320., 400.), 6., (w, h), &room, &[]);
		let zone = Rect { x0: x_glass, x1: x_glass + w, y0: y_glass, y1: y_glass + h };
		assert!(!zone.collides(room.glass[0], 0., 0.), "the hover name overlaps the glass at {zone:?}");
		// A star on the right side of the glass keeps its hover name right of the glass too.
		let (x_right, y_right) = hover_name_pos((1118., 400.), 6., (w, h), &room, &[]);
		let zone_r = Rect { x0: x_right, x1: x_right + w, y0: y_right, y1: y_right + h };
		assert!(!zone_r.collides(room.glass[0], 0., 0.), "the right hover name overlaps the glass at {zone_r:?}");
		// Narrow 100 px side bands (beside an open sidebar at 1440): both wrapped labels and a tight
		// 92 px single word yield outer margin before ever touching the chat or Study Plan glass.
		let narrow = SkyRoom::new((1134., 852.), [Rect { x0: 100., x1: 650., y0: 12., y1: 840. }, Rect { x0: 666., x1: 1034., y0: 12., y1: 666. }]);
		assert_eq!(narrow.hover_band_width((50., 400.)), 100. - 2. * NAME_EDGE);
		assert_eq!(narrow.hover_band_width((1084., 400.)), 100. - 2. * NAME_EDGE);
		for (star_x, label_w) in [(50., 76.), (50., 92.), (1084., 76.), (1084., 92.)] {
			let (lx, ly) = hover_name_pos((star_x, 400.), 6., (label_w, 24.), &narrow, &[]);
			let z = Rect { x0: lx, x1: lx + label_w, y0: ly, y1: ly + 24. };
			for g in &narrow.glass {
				assert!(!z.collides(*g, 0., 0.), "narrow-band hover name (w={label_w}) at {z:?} overlaps glass {g:?}");
			}
			assert!(z.x0 >= 2. && z.x1 <= narrow.page.0 - 2., "narrow-band hover name left window at {z:?}");
		}
	}
}
