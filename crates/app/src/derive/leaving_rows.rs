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
}
