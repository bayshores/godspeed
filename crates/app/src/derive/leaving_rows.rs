//! The rows a list draws while some of them leave: the rows now, each shown, and those drawn last
//! frame that are no longer in the list, each where it stood and not shown, until they have gone.

/// `now` with each of `was` that is not among them put back after the row that stood before it (at
/// the top if none is left), marked not shown.
pub(crate) fn with_leaving<T: Clone>(was: &[T], now: &[T], same: impl Fn(&T, &T) -> bool) -> Vec<(T, bool)> {
	let mut rows: Vec<(T, bool)> = now.iter().cloned().map(|row| (row, true)).collect();
	let mut after = 0;
	for row in was {
		match rows.iter().position(|(drawn, _)| same(drawn, row)) {
			Some(at) => after = at + 1,
			None => {
				rows.insert(after, (row.clone(), false));
				after += 1;
			}
		}
	}
	rows
}

/// The places in `now` of the rows that are in `was` too but stand in another order among the rows
/// both hold: the fewest rows whose move puts the rest in order. A list draws each as a row that goes
/// from where it stood and one that comes where it stands, never as one that jumps.
pub(crate) fn moved_rows<T: PartialEq>(was: &[T], now: &[T]) -> Vec<usize> {
	let held: Vec<(usize, usize)> = now.iter().enumerate().filter_map(|(at, row)| was.iter().position(|old| old == row).map(|before| (at, before))).collect();
	// For each held row, the longest run ending at it that keeps the old order, and the row before it.
	let mut runs: Vec<(usize, Option<usize>)> = Vec::new();
	for (i, (_, before)) in held.iter().enumerate() {
		let longest = (0..i).filter(|j| held[*j].1 < *before).max_by_key(|j| runs[*j].0);
		runs.push((longest.map_or(1, |j| runs[j].0 + 1), longest));
	}
	let mut stays = Vec::new();
	let mut at = (0..held.len()).max_by_key(|i| runs[*i].0);
	while let Some(i) = at {
		stays.push(held[i].0);
		at = runs[i].1;
	}
	held.iter().map(|(at, _)| *at).filter(|at| !stays.contains(at)).collect()
}

#[cfg(test)]
mod tests {
	use super::*;

	fn rows(was: &[u8], now: &[u8]) -> Vec<(u8, bool)> {
		with_leaving(was, now, |a, b| a == b)
	}

	#[test]
	fn a_row_that_leaves_stays_where_it_stood() {
		assert_eq!(rows(&[1, 2, 3], &[1, 3]), [(1, true), (2, false), (3, true)]);
		assert_eq!(rows(&[1, 2, 3], &[2, 3]), [(1, false), (2, true), (3, true)]);
		assert_eq!(rows(&[1, 2, 3], &[1, 2]), [(1, true), (2, true), (3, false)]);
	}

	#[test]
	fn rows_that_leave_together_keep_their_order() {
		assert_eq!(rows(&[1, 2, 3, 4], &[1, 4]), [(1, true), (2, false), (3, false), (4, true)]);
		assert_eq!(rows(&[1, 2, 3], &[]), [(1, false), (2, false), (3, false)]);
	}

	#[test]
	fn new_rows_and_none_leaving_change_nothing() {
		assert_eq!(rows(&[1, 2], &[1, 2, 3]), [(1, true), (2, true), (3, true)]);
		assert_eq!(rows(&[], &[4, 5]), [(4, true), (5, true)]);
	}

	#[test]
	fn rows_that_change_their_order_are_the_fewest_that_must_move() {
		assert_eq!(moved_rows(&[1, 2, 3, 4], &[1, 2, 3, 4]), Vec::<usize>::new());
		assert_eq!(moved_rows(&[1, 2, 3, 4], &[1, 3, 4, 2]), [3]);
		assert_eq!(moved_rows(&[1, 2, 3, 4], &[4, 1, 2, 3]), [0]);
		assert_eq!(moved_rows(&[1, 2, 3], &[9, 1, 8, 3]), Vec::<usize>::new());
		assert_eq!(moved_rows(&[1, 2], &[3, 4]), Vec::<usize>::new());
	}
}
