//! Pure windowing and drag-aperture math for the minimizable and draggable right-column Plan card.
//!
//! Keeps the current step (or homework focus) centered with its k-nearest neighbors, spilling
//! unused slots onto the other side near Step 1 or Step N. Piecewise-linear interpolation through
//! exact measured row knots `(H(k), Y(k))` guarantees zero jump on `mouse_down` and `mouse_up`
//! handoff, even with variable-height wrapped step titles.

/// Default number of visible rows when compacting the Plan card via its header toggle.
pub(crate) const DEFAULT_COMPACT_ROWS: usize = 3;

/// Hysteresis deadband around row-count midpoints during vertical drag (as a fraction of the step
/// between adjacent knot heights), preventing chatter at row boundaries.
const DRAG_HYSTERESIS: f32 = 0.18;

/// Persisted compact state and preferred compact row count for the right-column Plan card.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct PlanCardSize {
	pub(crate) compact: bool,
	pub(crate) compact_rows: usize,
}

impl Default for PlanCardSize {
	fn default() -> Self {
		Self { compact: false, compact_rows: DEFAULT_COMPACT_ROWS }
	}
}

impl PlanCardSize {
	/// Builds a `PlanCardSize`, enforcing `compact_rows >= 1`.
	pub(crate) fn new(compact: bool, compact_rows: usize) -> Self {
		Self { compact, compact_rows: compact_rows.max(1) }
	}

	/// True when the card is effectively compacted for a plan of `total` items (requires at least
	/// two items so a 1-step plan never hides its only step).
	pub(crate) fn is_compacted(self, total: usize) -> bool {
		self.compact && total >= 2
	}

	/// Maximum visible rows for a plan of `total` items, or `None` when expanded. Clamps the saved
	/// compact count to `1..=(total - 1)` so toggling compact on a short plan always shrinks it
	/// without overwriting `compact_rows`.
	pub(crate) fn effective_max_visible(self, total: usize) -> Option<usize> {
		(self.compact && total >= 2).then(|| self.compact_rows.clamp(1, total - 1))
	}

	/// Flips compact/expanded state without ever overwriting `compact_rows`.
	pub(crate) fn toggled(self) -> Self {
		Self { compact: !self.compact, compact_rows: self.compact_rows.max(1) }
	}

	/// State committed after releasing a vertical resize drag at `committed_k` visible rows.
	/// Dragging to `total` (or beyond) promotes to expanded while preserving `compact_rows`, so
	/// later teacher-added steps are never clipped.
	pub(crate) fn after_drag(self, committed_k: usize, total: usize) -> Self {
		if total <= 1 || committed_k >= total {
			Self { compact: false, compact_rows: self.compact_rows.max(1) }
		} else {
			Self { compact: true, compact_rows: committed_k.max(1) }
		}
	}

	/// Steps the visible row count by `delta` (`-1` for `ArrowUp`, `+1` for `ArrowDown`) on a plan
	/// of `total` items.
	pub(crate) fn step_by_keys(self, delta: isize, total: usize) -> Self {
		if total <= 1 {
			return self;
		}
		let current = self.effective_max_visible(total).unwrap_or(total);
		let next = (current as isize + delta).clamp(1, total as isize) as usize;
		self.after_drag(next, total)
	}
}

/// The step a plan stands at: the current one, else the first not `done`. None once every step is.
pub(crate) fn step_shown(current: Option<usize>, done: impl IntoIterator<Item = bool>) -> Option<usize> {
	current.or_else(|| done.into_iter().position(|done| !done))
}

/// Focus step index for a study plan: active step, or last completed step when finished, or `0`.
pub(crate) fn plan_focus_index(total: usize, current: Option<usize>, done: usize) -> usize {
	if total == 0 {
		return 0;
	}
	current.unwrap_or_else(|| done.saturating_sub(1)).min(total - 1)
}

/// Focus problem index for a homework problem list: open problem, else first undone problem, else
/// the last problem.
pub(crate) fn homework_focus_index(open: Option<usize>, first_undone: Option<usize>, total: usize) -> usize {
	if total == 0 {
		return 0;
	}
	open.or(first_undone).unwrap_or(total - 1).min(total - 1)
}

/// Slice `[start, end)` of visible rows in the Plan card, plus whether hidden rows exist above or
/// below the window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct PlanWindow {
	pub(crate) start: usize,
	pub(crate) end: usize,
	pub(crate) has_above: bool,
	pub(crate) has_below: bool,
}

impl PlanWindow {
	/// Number of visible rows in this window.
	pub(crate) fn len(self) -> usize {
		self.end.saturating_sub(self.start)
	}
}

/// Computes the k-nearest visible row window centered around `focus`, spilling unused slots onto
/// the opposite side near the start or end of the list. Even `k` biases one extra slot forward
/// toward upcoming steps.
pub(crate) fn visible_plan_window(total: usize, focus: usize, max_visible: Option<usize>) -> PlanWindow {
	if total == 0 {
		return PlanWindow { start: 0, end: 0, has_above: false, has_below: false };
	}
	let Some(max_k) = max_visible else {
		return PlanWindow { start: 0, end: total, has_above: false, has_below: false };
	};
	if total == 1 || max_k >= total {
		return PlanWindow { start: 0, end: total, has_above: false, has_below: false };
	}
	let k = max_k.clamp(1, total);
	let c = focus.min(total - 1);
	let before = (k - 1) / 2;
	let start = c.saturating_sub(before).min(total - k);
	let end = start + k;
	PlanWindow { start, end, has_above: start > 0, has_below: end < total }
}

/// Exact `(height, view_y)` knots for every discrete visible row count `k = 1..=total`, computed
/// from measured `(top, bottom)` row spans relative to row 0's top. Index `k - 1` holds `(H(k), Y(k))`.
pub(crate) fn window_knots(spans: &[(f32, f32)], focus: usize) -> Vec<(f32, f32)> {
	let total = spans.len();
	if total == 0 {
		return Vec::new();
	}
	(1..=total)
		.map(|k| {
			let win = visible_plan_window(total, focus, Some(k));
			let y = spans[win.start].0;
			let h = (spans[win.end - 1].1 - y).max(0.);
			(h, y)
		})
		.collect()
}

/// Clamps `live_h` to `[H(1), H(total)]` and piecewise-linearly interpolates `view_y` between
/// adjacent `(H(k), Y(k))` knots, guaranteeing 0.000 px vertical jump on `mouse_down` and on
/// `Settling -> Idle` handoff for every odd/even `k` and variable wrapped-row height.
pub(crate) fn drag_aperture(spans: &[(f32, f32)], focus: usize, live_h: f32) -> (f32, f32) {
	let knots = window_knots(spans, focus);
	let Some(&(min_h, min_y)) = knots.first() else {
		return (0., 0.);
	};
	let &(max_h, max_y) = knots.last().unwrap_or(&(min_h, min_y));
	let clamped = live_h.clamp(min_h, max_h);
	if clamped <= min_h {
		return (min_h, min_y);
	}
	if clamped >= max_h {
		return (max_h, max_y);
	}
	for pair in knots.windows(2) {
		let ((h0, y0), (h1, y1)) = (pair[0], pair[1]);
		if clamped <= h1 {
			let span = h1 - h0;
			let t = if span > 1e-4 { ((clamped - h0) / span).clamp(0., 1.) } else { 0. };
			return (clamped, y0 + (y1 - y0) * t);
		}
	}
	(clamped, max_y)
}

/// Maps a continuous drag height `live_h` to a discrete row count `1..=total` using exact knot
/// heights `H(k)` and a `DRAG_HYSTERESIS` deadband around midpoints so fast drags and boundary
/// wobbles never chatter.
pub(crate) fn drag_rows_from_heights(spans: &[(f32, f32)], focus: usize, live_h: f32, prev_k: usize) -> usize {
	let total = spans.len();
	if total <= 1 {
		return total;
	}
	let knots = window_knots(spans, focus);
	let mut k = prev_k.clamp(1, total);
	while k < total {
		let h0 = knots[k - 1].0;
		let h1 = knots[k].0;
		let threshold = 0.5 * (h0 + h1) + DRAG_HYSTERESIS * (h1 - h0);
		if live_h >= threshold {
			k += 1;
		} else {
			break;
		}
	}
	while k > 1 {
		let h_prev = knots[k - 2].0;
		let h_cur = knots[k - 1].0;
		let threshold = 0.5 * (h_prev + h_cur) - DRAG_HYSTERESIS * (h_cur - h_prev);
		if live_h <= threshold {
			k -= 1;
		} else {
			break;
		}
	}
	k
}

#[cfg(test)]
mod tests {
	use super::*;

	fn uniform_spans(count: usize, row_h: f32, gap: f32) -> Vec<(f32, f32)> {
		(0..count)
			.map(|i| {
				let top = i as f32 * (row_h + gap);
				(top, top + row_h)
			})
			.collect()
	}

	fn spans_from_heights(heights: &[f32], gap: f32) -> Vec<(f32, f32)> {
		let mut y = 0.;
		let mut out = Vec::with_capacity(heights.len());
		for (i, &h) in heights.iter().enumerate() {
			if i > 0 {
				y += gap;
			}
			out.push((y, y + h));
			y += h;
		}
		out
	}

	#[test]
	fn visible_window_centers_around_focus_and_spills_near_edges() {
		// 16 steps, k = 5: Step 1 -> 1..5, Step 2 -> 1..5, Step 8 -> 6..10, Step 15 -> 12..16, Step 16 -> 12..16.
		assert_eq!(visible_plan_window(16, 0, Some(5)), PlanWindow { start: 0, end: 5, has_above: false, has_below: true });
		assert_eq!(visible_plan_window(16, 1, Some(5)), PlanWindow { start: 0, end: 5, has_above: false, has_below: true });
		assert_eq!(visible_plan_window(16, 7, Some(5)), PlanWindow { start: 5, end: 10, has_above: true, has_below: true });
		assert_eq!(visible_plan_window(16, 14, Some(5)), PlanWindow { start: 11, end: 16, has_above: true, has_below: false });
		assert_eq!(visible_plan_window(16, 15, Some(5)), PlanWindow { start: 11, end: 16, has_above: true, has_below: false });

		// Even k = 4 at Step 8 (index 7) of 16 -> 1 above + 2 below = indices 6..10 (Steps 7..10).
		assert_eq!(visible_plan_window(16, 7, Some(4)), PlanWindow { start: 6, end: 10, has_above: true, has_below: true });
		// k = 2 -> current + next (or prev + current at the very last step).
		assert_eq!(visible_plan_window(16, 7, Some(2)), PlanWindow { start: 7, end: 9, has_above: true, has_below: true });
		assert_eq!(visible_plan_window(16, 15, Some(2)), PlanWindow { start: 14, end: 16, has_above: true, has_below: false });
		// k = 1 -> only the focused step.
		assert_eq!(visible_plan_window(16, 7, Some(1)), PlanWindow { start: 7, end: 8, has_above: true, has_below: true });
		assert_eq!(visible_plan_window(16, 0, Some(1)), PlanWindow { start: 0, end: 1, has_above: false, has_below: true });
		assert_eq!(visible_plan_window(16, 15, Some(1)), PlanWindow { start: 15, end: 16, has_above: true, has_below: false });

		// Expanded, total <= 1, or k >= total returns all rows with no hidden edges.
		assert_eq!(visible_plan_window(0, 0, Some(3)), PlanWindow { start: 0, end: 0, has_above: false, has_below: false });
		assert_eq!(visible_plan_window(1, 0, Some(1)), PlanWindow { start: 0, end: 1, has_above: false, has_below: false });
		assert_eq!(visible_plan_window(4, 2, None), PlanWindow { start: 0, end: 4, has_above: false, has_below: false });
		assert_eq!(visible_plan_window(4, 2, Some(5)), PlanWindow { start: 0, end: 4, has_above: false, has_below: false });
	}

	#[test]
	fn plan_card_size_toggle_preserves_compact_rows_and_avoids_dead_clicks_on_short_plans() {
		let saved = PlanCardSize::new(false, 5);
		// Toggling on a 3-step plan shrinks to 2 visible rows without clobbering saved `compact_rows = 5`.
		let compacted = saved.toggled();
		assert!(compacted.is_compacted(3));
		assert_eq!(compacted.compact_rows, 5, "toggled must preserve compact_rows");
		assert_eq!(compacted.effective_max_visible(3), Some(2), "short 3-step plan shrinks to 2 rows (zero dead click)");
		assert_eq!(compacted.effective_max_visible(2), Some(1), "2-step plan shrinks to 1 row");
		assert_eq!(compacted.effective_max_visible(1), None, "1-step plan never compacts");
		assert!(!compacted.is_compacted(1));
		// Returning to a 16-step plan still uses the user's saved 5 rows.
		assert_eq!(compacted.effective_max_visible(16), Some(5));

		// Dragging to full total promotes to Expanded while keeping `compact_rows` for later toggle.
		let expanded = compacted.after_drag(16, 16);
		assert_eq!(expanded, PlanCardSize { compact: false, compact_rows: 5 });
		// Dragging to a smaller k updates compact_rows and compacts.
		let dragged = expanded.after_drag(4, 16);
		assert_eq!(dragged, PlanCardSize { compact: true, compact_rows: 4 });
		// Dragging past 0 clamps to 1.
		let clamped = dragged.after_drag(0, 16);
		assert_eq!(clamped, PlanCardSize { compact: true, compact_rows: 1 });
	}

	#[test]
	fn a_plan_stands_at_its_current_step_else_its_first_not_done_else_at_none() {
		assert_eq!(step_shown(Some(2), [false, true, false]), Some(2));
		assert_eq!(step_shown(None, [false, true, false]), Some(0));
		assert_eq!(step_shown(None, [true, true, false]), Some(2));
		assert_eq!(step_shown(None, [true, true, true]), None);
	}

	#[test]
	fn focus_index_handles_active_completed_and_homework_plans() {
		assert_eq!(plan_focus_index(0, None, 0), 0);
		assert_eq!(plan_focus_index(6, Some(2), 2), 2);
		assert_eq!(plan_focus_index(6, Some(99), 2), 5);
		// Completed study plan (`current == None`) anchors on last completed step.
		assert_eq!(plan_focus_index(6, None, 6), 5);
		assert_eq!(plan_focus_index(6, None, 0), 0);
		// Homework list anchors on open problem, else first undone, else last.
		assert_eq!(homework_focus_index(Some(3), Some(1), 8), 3);
		assert_eq!(homework_focus_index(None, Some(4), 8), 4);
		assert_eq!(homework_focus_index(None, None, 8), 7);
		assert_eq!(homework_focus_index(None, None, 0), 0);
	}

	#[test]
	fn piecewise_linear_drag_aperture_hits_every_discrete_knot_with_zero_jump() {
		// Mix of 1-line (36), 2-line (56), and 3-line (76) wrapped titles.
		let spans = spans_from_heights(&[36., 56., 36., 76., 36., 56., 36., 36.], 4.);
		for focus in 0..spans.len() {
			let knots = window_knots(&spans, focus);
			assert_eq!(knots.len(), spans.len());
			// Knot heights strictly increase and view_y never increases as k grows.
			for pair in knots.windows(2) {
				assert!(pair[1].0 > pair[0].0, "focus {focus}: knot heights not strictly increasing: {knots:?}");
				assert!(pair[1].1 <= pair[0].1 + 1e-4, "focus {focus}: knot view_y moved down: {knots:?}");
			}
			// Evaluating `drag_aperture` at every H(k) reproduces (H(k), Y(k)) to 0.000 px!
			for &(hk, yk) in &knots {
				let (h, y) = drag_aperture(&spans, focus, hk);
				assert!((h - hk).abs() < 1e-4 && (y - yk).abs() < 1e-4, "focus {focus}: jump at knot ({hk}, {yk}) -> ({h}, {y})");
			}
			// Clamping beyond min/max holds exact ends.
			let (h_lo, y_lo) = drag_aperture(&spans, focus, -50.);
			assert_eq!((h_lo, y_lo), knots[0]);
			let (h_hi, y_hi) = drag_aperture(&spans, focus, 5000.);
			assert_eq!((h_hi, y_hi), *knots.last().unwrap());
		}
	}

	#[test]
	fn drag_rows_from_heights_uses_hysteresis_and_handles_variable_rows() {
		let spans = spans_from_heights(&[36., 76., 36., 56., 36., 36.], 4.);
		let focus = 2;
		let knots = window_knots(&spans, focus);
		// Starting at k = 3, wobbling around midpoint between H(3) and H(4) stays at 3 until crossing +0.18 deadband.
		let h3 = knots[2].0;
		let h4 = knots[3].0;
		let mid = 0.5 * (h3 + h4);
		assert_eq!(drag_rows_from_heights(&spans, focus, mid, 3), 3, "exact midpoint must not chatter upward");
		assert_eq!(drag_rows_from_heights(&spans, focus, mid + 0.17 * (h4 - h3), 3), 3, "just inside upward deadband stays at 3");
		assert_eq!(drag_rows_from_heights(&spans, focus, mid + 0.19 * (h4 - h3), 3), 4, "past upward deadband advances to 4");
		// Once at 4, retreating to exact midpoint stays at 4 until crossing -0.18 deadband.
		assert_eq!(drag_rows_from_heights(&spans, focus, mid, 4), 4, "exact midpoint must not chatter downward");
		assert_eq!(drag_rows_from_heights(&spans, focus, mid - 0.17 * (h4 - h3), 4), 4, "just inside downward deadband stays at 4");
		assert_eq!(drag_rows_from_heights(&spans, focus, mid - 0.19 * (h4 - h3), 4), 3, "past downward deadband retreats to 3");
		// Fast drag spanning multiple rows jumps straight to ends.
		let uniform = uniform_spans(10, 36., 4.);
		assert_eq!(drag_rows_from_heights(&uniform, 4, 0., 6), 1);
		assert_eq!(drag_rows_from_heights(&uniform, 4, 9999., 1), 10);
	}

	#[test]
	fn keyboard_stepping_clamps_and_promotes_to_expanded_at_total() {
		let expanded = PlanCardSize::default();
		// Expanded on 5-step plan -> ArrowUp goes to compact 4.
		let s4 = expanded.step_by_keys(-1, 5);
		assert_eq!(s4, PlanCardSize { compact: true, compact_rows: 4 });
		// ArrowDown from 4 on 5-step plan -> Expanded (preserves compact_rows = 4).
		let back = s4.step_by_keys(1, 5);
		assert_eq!(back, PlanCardSize { compact: false, compact_rows: 4 });
		// ArrowUp at 1 clamps at 1.
		let s1 = PlanCardSize::new(true, 1).step_by_keys(-1, 5);
		assert_eq!(s1, PlanCardSize { compact: true, compact_rows: 1 });
	}
}
