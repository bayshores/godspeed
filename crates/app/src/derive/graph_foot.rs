//! The Graph's foot laid out by its width alone: each part's line comes from the widest that part
//! ever gets, so moving the camera, the counts changing or Whole space coming and going never
//! changes the foot's height, nor with it the picture's.

/// Room between parts on a line.
pub(crate) const PART_GAP: f32 = 12.;
/// Room before the zoom keys when they share a line.
const ZOOM_GAP: f32 = 16.;
/// Least and widest the Graph's Find field gets inside the foot row.
pub(crate) const FIND_FIELD_MIN: f32 = 150.;
pub(crate) const FIND_FIELD_MAX: f32 = 320.;
/// Room between the Graph's Find field and its Close key.
pub(crate) const FIND_CLOSE_GAP: f32 = 8.;

/// The line of each part, in order, and of the zoom keys, which come last at the right.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct FootLines {
	pub(crate) parts: Vec<usize>,
	pub(crate) zoom: usize,
}

impl FootLines {
	/// How many lines the foot has.
	pub(crate) fn count(&self) -> usize {
		self.zoom + 1
	}
}

/// The lines in `room` for parts at most `widest` wide, set in order, and zoom keys `zoom` wide
/// after them. A part starts a new line when it would not fit after the one before it.
/// When `find` is `Some((index, min_open))`, `index` also starts a new line if its open field plus
/// Close (`min_open`) would not fit after the counts on line 0.
pub(crate) fn foot_lines(widest: &[f32], find: Option<(usize, f32)>, zoom: f32, room: f32) -> FootLines {
	let (mut line, mut end) = (0, 0f32);
	let counts_widest = widest.first().copied().unwrap_or(0.);
	let parts = widest
		.iter()
		.enumerate()
		.map(|(at, &w)| {
			let needs_room = end > 0. && end + PART_GAP + w > room;
			let needs_find_room = find.is_some_and(|(idx, min_open)| at == idx && line == 0 && end > 0. && counts_widest + PART_GAP + min_open > room);
			if needs_room || needs_find_room {
				(line, end) = (line + 1, 0.);
			}
			end += if end > 0. { PART_GAP } else { 0. } + w;
			line
		})
		.collect();
	let zoom = if end > 0. && end + ZOOM_GAP + zoom > room { line + 1 } else { line };
	FootLines { parts, zoom }
}

/// Width of the open Find field on `find_index`'s line: takes the room left by the hidden action
/// keys between the counts (when on line 0) and the zoom keys (when on the same line), clamped to
/// `FIND_FIELD_MIN..=FIND_FIELD_MAX`.
pub(crate) fn find_field_width(lines: &FootLines, find_index: usize, counts_widest: f32, zoom: f32, close_w: f32, room: f32) -> f32 {
	let line = lines.parts[find_index];
	let left = if line == 0 { counts_widest + PART_GAP } else { 0. };
	let right = if lines.zoom == line { ZOOM_GAP + zoom } else { 0. };
	(room - left - right - close_w - FIND_CLOSE_GAP).floor().clamp(FIND_FIELD_MIN, FIND_FIELD_MAX)
}

#[cfg(test)]
mod tests {
	use super::{FIND_CLOSE_GAP, FIND_FIELD_MAX, FIND_FIELD_MIN, FootLines, PART_GAP, find_field_width, foot_lines};

	#[test]
	fn the_zoom_keys_take_the_second_line_first_then_parts_from_the_end() {
		let widest = [300., 100., 120., 110., 120.];
		let one_line: f32 = widest.iter().sum::<f32>() + 4. * PART_GAP;
		assert_eq!(foot_lines(&widest, None, 140., one_line + 16. + 140.), FootLines { parts: vec![0; 5], zoom: 0 });
		assert_eq!(foot_lines(&widest, None, 140., one_line + 100.), FootLines { parts: vec![0; 5], zoom: 1 }, "the zoom keys go down first");
		assert_eq!(foot_lines(&widest, None, 140., one_line - 1.), FootLines { parts: vec![0, 0, 0, 0, 1], zoom: 1 }, "then the last part, beside the zoom keys");
		assert_eq!(foot_lines(&widest, None, 140., 400.).count(), 3);
	}

	#[test]
	fn find_field_fits_between_counts_and_zoom_without_adding_a_line() {
		let widest = [330., 90., 64., 128., 122., 124.];
		let min_open = FIND_FIELD_MIN + FIND_CLOSE_GAP + 40.;
		for room in [592., 672., 1036., 1200., 2136.] {
			let lines = foot_lines(&widest, Some((2, min_open)), 140., room);
			let field_w = find_field_width(&lines, 2, widest[0], 140., 40., room);
			assert!((FIND_FIELD_MIN..=FIND_FIELD_MAX).contains(&field_w), "room {room}: field_w {field_w}");
			let left = if lines.parts[2] == 0 { widest[0] + PART_GAP } else { 0. };
			let right = if lines.zoom == lines.parts[2] { 16. + 140. } else { 0. };
			assert!(left + field_w + FIND_CLOSE_GAP + 40. + right <= room + 0.5, "room {room}: open Find overflows its line");
		}
		// Even in the narrow band where closed Find would fit on line 0 but open Find would not,
		// Find wraps to line 1 so open Find still fits without changing the foot's height.
		let tight = 520.;
		let lines = foot_lines(&widest, Some((2, min_open)), 140., tight);
		assert_eq!(lines.parts[2], 1, "tight room {tight} wraps Find to line 1");
		let field_w = find_field_width(&lines, 2, widest[0], 140., 40., tight);
		assert!((FIND_FIELD_MIN..=FIND_FIELD_MAX).contains(&field_w));
	}
}
