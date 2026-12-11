//! The Graph's foot laid out by its width alone: each part's line comes from the widest that part
//! ever gets, so moving the camera, the counts changing or Whole space coming and going never
//! changes the foot's height, nor with it the picture's.

/// Room between parts on a line.
pub(crate) const PART_GAP: f32 = 12.;
/// Room before the zoom keys when they share a line.
const ZOOM_GAP: f32 = 16.;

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
pub(crate) fn foot_lines(widest: &[f32], zoom: f32, room: f32) -> FootLines {
	let (mut line, mut end) = (0, 0f32);
	let parts = widest
		.iter()
		.map(|&w| {
			if end > 0. && end + PART_GAP + w > room {
				(line, end) = (line + 1, 0.);
			}
			end += if end > 0. { PART_GAP } else { 0. } + w;
			line
		})
		.collect();
	let zoom = if end > 0. && end + ZOOM_GAP + zoom > room { line + 1 } else { line };
	FootLines { parts, zoom }
}

/// Where each part starts on its line in `lines`, the shown ones packed from the left, `widths`
/// being what each takes now, None when it is not shown.
pub(crate) fn foot_xs(lines: &[usize], widths: &[Option<f32>]) -> Vec<f32> {
	let mut ends: Vec<Option<f32>> = Vec::new();
	lines
		.iter()
		.zip(widths)
		.map(|(&line, width)| {
			if ends.len() <= line {
				ends.resize(line + 1, None);
			}
			let x = ends[line].map_or(0., |end| end + PART_GAP);
			if let Some(width) = width {
				ends[line] = Some(x + width);
			}
			x
		})
		.collect()
}

#[cfg(test)]
mod tests {
	use super::{FootLines, PART_GAP, foot_lines, foot_xs};

	#[test]
	fn the_zoom_keys_take_the_second_line_first_then_parts_from_the_end() {
		let widest = [300., 100., 120., 110., 120.];
		let one_line: f32 = widest.iter().sum::<f32>() + 4. * PART_GAP;
		assert_eq!(foot_lines(&widest, 140., one_line + 16. + 140.), FootLines { parts: vec![0; 5], zoom: 0 });
		assert_eq!(foot_lines(&widest, 140., one_line + 100.), FootLines { parts: vec![0; 5], zoom: 1 }, "the zoom keys go down first");
		assert_eq!(foot_lines(&widest, 140., one_line - 1.), FootLines { parts: vec![0, 0, 0, 0, 1], zoom: 1 }, "then the last part, beside the zoom keys");
		assert_eq!(foot_lines(&widest, 140., 400.).count(), 3);
	}

	#[test]
	fn shown_parts_pack_from_the_left_of_their_line() {
		let lines = [0, 0, 0, 1, 1];
		assert_eq!(foot_xs(&lines, &[Some(200.), None, Some(100.), Some(90.), Some(80.)]), vec![0., 212., 212., 0., 102.]);
	}
}
