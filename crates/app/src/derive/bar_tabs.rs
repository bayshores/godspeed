//! Which of the top bar's tabs show and where each tile of the row sits. Tabs show in their order
//! while they fit, the open one always; the rest fold into one "N more" tile, and "+" ends the row.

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

/// The row for `row_in`.
pub(crate) fn lay_out(row_in: &RowIn<'_>) -> Row {
	let RowIn { tabs, drawn, open, more, plus, gap, room } = *row_in;
	let all: f32 = tabs.iter().map(|w| w + gap).sum::<f32>() + plus;
	let shown: Vec<usize> = if all <= room {
		(0..tabs.len()).collect()
	} else {
		// The widest "N more" there could be, so what is decided here still fits once counted.
		let folded_most = tabs.len() - usize::from(open.is_some());
		// Each tab counts its own gap, as "N more" does; "+" ends the row.
		let mut left = room - plus - more(folded_most) - gap - open.map_or(0., |at| tabs[at] + gap);
		let mut shown = Vec::new();
		for (at, width) in tabs.iter().enumerate() {
			if Some(at) == open {
				shown.push(at);
				continue;
			}
			if width + gap > left {
				break;
			}
			left -= width + gap;
			shown.push(at);
		}
		if let Some(at) = open.filter(|at| !shown.contains(at)) {
			shown.push(at);
		}
		shown
	};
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
	fn in_too_little_room_the_open_tab_still_shows() {
		let laid = row(&[60., 60., 300.], Some(2), 200.);
		assert_eq!(laid.hidden, vec![0, 1]);
		assert_eq!(laid.tiles.first(), Some(&(Tile::Tab(2), 0.)));
	}
}
