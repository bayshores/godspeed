//! Which of the top bar's tabs show, how long their names are and where each tile of the row sits.
//! A crowded row gives way in one order: in the wide look its names shorten, the open tab's last
//! (`names_in`); then it takes the compact look, which has no tags; then, in their order, tabs fold
//! into one "N more" tile, the open one never. "+" ends the row. A tile that leaves the row rides
//! out behind the tile it followed.

use super::bar_look::WIDE_FROM;

/// What the row is laid out from, in points.
pub(crate) struct RowIn<'a> {
	/// Each tab's width, in the bar's order, as the fold counts it.
	pub(crate) tabs: &'a [f32],
	/// Each tab's width as drawn, which places the tiles: an open tab's crumb takes the room left
	/// over, which may be more than the fold kept for it.
	pub(crate) drawn: &'a [f32],
	/// The open tab, which always shows.
	pub(crate) open: Option<usize>,
	/// The "N more" tile's width for a count of hidden tabs.
	pub(crate) more: &'a dyn Fn(usize) -> f32,
	pub(crate) plus: f32,
	pub(crate) gap: f32,
	/// The room the row may take.
	pub(crate) room: f32,
}

/// One tile of the row.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Tile {
	/// A tab, by its place in the bar's order.
	Tab(usize),
	More,
	Plus,
}

#[derive(Debug, PartialEq)]
pub(crate) struct Row {
	/// The tabs folded into "N more", in order; empty when all fit.
	pub(crate) hidden: Vec<usize>,
	/// Each tile in the row's order with its left edge from the row's start.
	pub(crate) tiles: Vec<(Tile, f32)>,
}

/// How many tabs a room shows: from each room in `steps`, narrowest first, the count beside it,
/// and under the first only the open tab.
#[derive(Debug, PartialEq)]
pub(crate) struct Shows {
	least: usize,
	steps: Vec<(f32, usize)>,
}

impl Shows {
	/// The counts for `tabs`, each tab's width as the fold counts it, with `open` the tab that always
	/// shows, `more` the "N more" tile's width for a count, `plus` the "+" tile's and `gap` the room
	/// after each tile.
	pub(crate) fn of(tabs: &[f32], open: Option<usize>, more: &dyn Fn(usize) -> f32, plus: f32, gap: f32) -> Shows {
		let least = usize::from(open.is_some());
		let every_tab: f32 = tabs.iter().map(|w| w + gap).sum::<f32>() + plus;
		// The widest "N more" there could be, so what is decided here still fits once counted. Each tab
		// counts its own gap, as "N more" does; "+" ends the row.
		let mut from = plus + more(tabs.len() - least) + gap + open.map_or(0., |at| tabs[at] + gap);
		let mut steps = Vec::new();
		for (count, width) in tabs.iter().enumerate().filter(|(at, _)| Some(*at) != open).map(|(_, width)| width).enumerate() {
			if from >= every_tab {
				break;
			}
			steps.push((from, least + count));
			from += width + gap;
		}
		steps.push((every_tab, tabs.len()));
		Shows { least, steps }
	}

	/// How many tabs show in `room`.
	pub(crate) fn count(&self, room: f32) -> usize {
		self.steps.iter().rev().find(|(from, _)| *from <= room).map_or(self.least, |&(_, count)| count)
	}

	/// The rooms from which more tabs show, narrowest first.
	pub(crate) fn rooms(&self) -> impl Iterator<Item = f32> + '_ {
		self.steps.iter().map(|&(from, _)| from)
	}

	/// The room every tab takes.
	pub(crate) fn every_tab(&self) -> f32 {
		self.steps.last().map_or(0., |&(from, _)| from)
	}
}

/// Each tab's name room in a row `short` points short of every tab with its name whole, from each
/// name's room whole and at its least. The names longer than their least give the room up in
/// proportion to how far they are over it, so the longest gives the most, and the open tab's gives
/// only once the others are at their least. None goes under its least.
pub(crate) fn names_in(names: &[(f32, f32)], open: Option<usize>, short: f32) -> Vec<f32> {
	let over = |at: usize| (names[at].0 - names[at].1).max(0.);
	let share = |room: f32, of: f32| if of > 0. { (room / of).clamp(0., 1.) } else { 0. };
	let others_over: f32 = (0..names.len()).filter(|&at| Some(at) != open).map(over).sum();
	let (others, open_gives) = (share(short, others_over), open.map_or(0., |at| share(short - others_over, over(at))));
	(0..names.len()).map(|at| names[at].0 - over(at) * if Some(at) == open { open_gives } else { others }).collect()
}

/// What a room shows of the row, from least to most: the compact look's tabs, one more from each
/// of its rooms (`compact`); then, in a window at least `WIDE_FROM` wide and from the room every tab
/// takes in the wide look with its name at its least, every tab and its tags, the names growing
/// with the room until every one is whole (`wide`, those two rooms).
pub(crate) struct Fill {
	pub(crate) compact: Shows,
	pub(crate) wide: (f32, f32),
}

/// How much of the row a room shows, in `Fill`'s order.
#[derive(PartialEq, PartialOrd)]
pub(crate) enum Level {
	/// The compact look, with this many tabs.
	Compact(usize),
	/// The wide look, with its names as long as this much room makes them.
	Wide(f32),
}

impl Fill {
	/// How much of the row `room` shows in a window `width` wide.
	pub(crate) fn level(&self, room: f32, width: f32) -> Level {
		if width >= WIDE_FROM && room >= self.wide.0 { Level::Wide(room.min(self.wide.1)) } else { Level::Compact(self.compact.count(room)) }
	}

	/// The rooms from which more shows and stays the same up to the next, narrowest first: from the
	/// last, every name is whole.
	pub(crate) fn rooms(&self) -> impl Iterator<Item = f32> + '_ {
		self.compact.rooms().chain(std::iter::once(self.wide.1))
	}
}

/// The row for `row_in`: the tabs in their order while they fit, the open one always; the rest
/// fold into "N more" from the first that does not fit.
pub(crate) fn lay_out(row_in: &RowIn<'_>) -> Row {
	let RowIn { tabs, drawn, open, more, plus, gap, room } = *row_in;
	let count = Shows::of(tabs, open, more, plus, gap).count(room);
	// The tabs before the first that does not fit, and the open one.
	let mut before = count - usize::from(open.is_some());
	let shown: Vec<usize> = (0..tabs.len())
		.filter(|&at| {
			let shows = count == tabs.len() || Some(at) == open || before > 0;
			if Some(at) != open && before > 0 {
				before -= 1;
			}
			shows
		})
		.collect();
	let hidden: Vec<usize> = (0..tabs.len()).filter(|at| !shown.contains(at)).collect();
	let mut tiles = Vec::new();
	let mut x = 0.;
	let mut place = |tile: Tile, width: f32| {
		tiles.push((tile, x));
		x += width + gap;
	};
	for &at in &shown {
		place(Tile::Tab(at), drawn[at]);
	}
	if !hidden.is_empty() {
		place(Tile::More, more(hidden.len()));
	}
	place(Tile::Plus, plus);
	Row { hidden, tiles }
}

/// The row's tiles in the order they are drawn: each of `shown`, and after it, marked as riding
/// out, each tile of `drawn_before` (the order drawn on the frame before) that no longer shows and
/// followed it there, before any tile that joins after it. Tiles that left before the first shown
/// one ride out at the row's start.
pub(crate) fn riding_out<K: Clone + PartialEq>(drawn_before: &[K], shown: &[K]) -> Vec<(K, bool)> {
	let gone = |key: &&K| !shown.contains(key);
	let riders_after = |at: Option<usize>| drawn_before.iter().skip(at.map_or(0, |at| at + 1)).take_while(gone).map(|key| (key.clone(), true));
	let mut order: Vec<(K, bool)> = riders_after(None).collect();
	for key in shown {
		order.push((key.clone(), false));
		if let Some(at) = drawn_before.iter().position(|before| before == key) {
			order.extend(riders_after(Some(at)));
		}
	}
	order
}

#[cfg(test)]
mod tests {
	use super::*;

	/// A "N more" tile 70 wide whatever the count.
	fn more(_: usize) -> f32 {
		70.
	}

	fn row(tabs: &[f32], open: Option<usize>, room: f32) -> Row {
		lay_out(&RowIn { tabs, drawn: tabs, open, more: &more, plus: 36., gap: 4., room })
	}

	#[test]
	fn every_tab_shows_while_all_fit_and_plus_ends_the_row() {
		let laid = row(&[60., 80.], Some(1), 400.);
		assert!(laid.hidden.is_empty());
		assert_eq!(laid.tiles, vec![(Tile::Tab(0), 0.), (Tile::Tab(1), 64.), (Tile::Plus, 148.)]);
		assert_eq!(row(&[60., 80.], None, 184.).hidden, Vec::<usize>::new(), "exactly the room fits");
	}

	#[test]
	fn tabs_fold_from_the_first_that_does_not_fit_and_the_open_one_stays() {
		// Room for the open tab (100), "N more" and "+", each tab and "N more" with its gap, leaves
		// 60 + 4 for one more tab.
		let tabs = [60., 60., 60., 100., 60.];
		let laid = row(&tabs, Some(3), 100. + 4. + 70. + 4. + 36. + 64.);
		assert_eq!(laid.hidden, vec![1, 2, 4]);
		let order: Vec<Tile> = laid.tiles.iter().map(|(tile, _)| *tile).collect();
		assert_eq!(order, vec![Tile::Tab(0), Tile::Tab(3), Tile::More, Tile::Plus]);
		assert_eq!(laid.tiles[1].1, 64., "the open tab sits after the shown ones, 4 apart");
	}

	#[test]
	fn a_tab_that_fits_exactly_shows_and_one_point_less_folds_it() {
		let tabs = [60., 60., 60., 100., 60.];
		let exact = 60. + 4. + 100. + 4. + 70. + 4. + 36.;
		assert_eq!(row(&tabs, Some(3), exact).hidden, vec![1, 2, 4]);
		assert_eq!(row(&tabs, Some(3), exact - 1.).hidden, vec![0, 1, 2, 4]);
		let laid = row(&tabs, Some(3), exact);
		let (_, plus_at) = laid.tiles.last().copied().unwrap_or((Tile::Plus, 0.));
		assert_eq!(plus_at + 36., exact, "the row ends on the room's edge");
	}

	#[test]
	fn a_later_narrow_tab_never_jumps_ahead_of_a_wider_one_that_did_not_fit() {
		let laid = row(&[60., 200., 20.], None, 260.);
		assert_eq!(laid.hidden, vec![1, 2]);
	}

	#[test]
	fn an_open_tab_drawn_wider_than_the_fold_kept_moves_the_tiles_after_it() {
		let laid = lay_out(&RowIn { tabs: &[60., 100.], drawn: &[60., 150.], open: Some(1), more: &more, plus: 36., gap: 4., room: 400. });
		assert!(laid.hidden.is_empty());
		assert_eq!(laid.tiles[2], (Tile::Plus, 64. + 154.));
	}

	#[test]
	fn the_counts_step_up_where_the_fold_shows_one_more_tab() {
		let tabs = [60., 60., 60., 100., 60.];
		let shows = Shows::of(&tabs, Some(3), &more, 36., 4.);
		// The open tab with "N more" and "+", then each tab before it, then all five at once.
		assert_eq!(shows.rooms().collect::<Vec<_>>(), vec![214., 278., 342., 396.]);
		assert_eq!(shows.every_tab(), 396.);
		for room in (150..=420).map(|room| room as f32) {
			let shown = tabs.len() - row(&tabs, Some(3), room).hidden.len();
			assert_eq!(shows.count(room), shown, "at {room}");
		}
		assert_eq!(Shows::of(&[60., 80.], None, &more, 36., 4.).count(10.), 0, "with no tab open, none");
	}

	#[test]
	fn names_over_their_least_give_way_by_how_far_over_and_the_open_one_last() {
		// Whole and least: 300 over 136 by 164, 200 by 64, 150 by 14, and the open 340 over 172 by 168.
		let names = [(300., 136.), (200., 136.), (150., 136.), (340., 172.)];
		assert_eq!(names_in(&names, Some(3), 0.), [300., 200., 150., 340.], "a row with room keeps every name whole");
		assert_eq!(names_in(&names, Some(3), -20.), [300., 200., 150., 340.], "and room to spare changes nothing");
		// 121 of the others' 242 over: each gives half of its own.
		assert_eq!(names_in(&names, Some(3), 121.), [218., 168., 143., 340.]);
		assert_eq!(names_in(&names, Some(3), 242.), [136., 136., 136., 340.], "the others reach their least together");
		assert_eq!(names_in(&names, Some(3), 326.), [136., 136., 136., 256.], "then the open name gives way");
		assert_eq!(names_in(&names, Some(3), 1000.), [136., 136., 136., 172.], "and none goes under its least");
		assert_eq!(names_in(&names, None, 205.), [218., 168., 143., 256.], "with no tab open, all give way together");
	}

	#[test]
	fn a_room_shows_tabs_then_tags_then_longer_names() {
		let fill = Fill { compact: Shows::of(&[60.; 5], Some(0), &|_| 70., 36., 4.), wide: (500., 900.) };
		assert!(fill.level(200., 1200.) < fill.level(400., 1200.), "more tabs in the compact look");
		assert!(fill.level(400., 1200.) < fill.level(500., 1200.), "then the wide look with every tag");
		assert!(fill.level(500., 1200.) < fill.level(600., 1200.), "then longer names");
		assert!(fill.level(900., 1200.) == fill.level(2000., 1200.), "until every name is whole");
		assert!(fill.level(600., 1000.) == fill.level(800., 1000.), "a window under 1080 keeps the compact look");
		assert_eq!(fill.rooms().collect::<Vec<_>>(), [174., 238., 302., 356., 900.]);
	}

	#[test]
	fn a_tile_that_left_rides_out_after_the_tile_it_followed_and_before_one_that_joined() {
		// Wider: the last tab joins and "N more" leaves.
		assert_eq!(riding_out(&["a", "b", "more", "plus"], &["a", "b", "c", "plus"]), vec![("a", false), ("b", false), ("more", true), ("c", false), ("plus", false)]);
		// Narrower: two tabs fold at once and "N more" joins.
		assert_eq!(riding_out(&["a", "b", "c", "plus"], &["a", "more", "plus"]), vec![("a", false), ("b", true), ("c", true), ("more", false), ("plus", false)]);
	}

	#[test]
	fn tiles_that_left_before_the_first_shown_one_ride_out_at_the_start_and_one_back_rides_no_more() {
		assert_eq!(riding_out(&["a", "b", "open", "plus"], &["open", "more", "plus"]), vec![("a", true), ("b", true), ("open", false), ("more", false), ("plus", false)]);
		assert_eq!(riding_out(&["a", "b", "more", "plus"], &["a", "b", "more", "plus"]), vec![("a", false), ("b", false), ("more", false), ("plus", false)], "nothing left");
		assert_eq!(riding_out(&["a", "more", "b", "plus"], &["a", "b", "plus"]), vec![("a", false), ("more", true), ("b", false), ("plus", false)], "b, riding before, is back");
	}

	#[test]
	fn in_too_little_room_the_open_tab_still_shows() {
		let laid = row(&[60., 60., 300.], Some(2), 200.);
		assert_eq!(laid.hidden, vec![0, 1]);
		assert_eq!(laid.tiles.first(), Some(&(Tile::Tab(2), 0.)));
	}
}
