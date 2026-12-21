//! What the headless performance checks (`scroll_perf`, `motion_perf`) share: the percentile they
//! report, and the switch that turns their wall-clock budgets on.

/// Set, the performance checks hold their wall-clock times to their budgets. Unset by default, so
/// CPU load on CI or a busy Mac never fails them; times depend on the build, so judge them in an
/// optimized one.
pub(crate) const GS_PERF_MS: &str = "GS_PERF_MS";

/// The `share` (0 to 1) quantile of `times` by nearest rank, or 0 with none.
pub(super) fn quantile(times: &[f64], share: f64) -> f64 {
	let mut sorted = times.to_vec();
	sorted.sort_by(f64::total_cmp);
	let at = ((sorted.len() as f64 * share).ceil() as usize).saturating_sub(1).min(sorted.len().saturating_sub(1));
	sorted.get(at).copied().unwrap_or(0.)
}

#[cfg(test)]
mod tests {
	use super::quantile;

	#[test]
	fn a_quantile_is_the_nearest_rank() {
		let times: Vec<f64> = (1..=20).map(f64::from).collect();
		assert_eq!(quantile(&times, 0.95), 19.);
		assert_eq!(quantile(&times, 0.5), 10.);
		assert_eq!(quantile(&times, 1.), 20.);
		assert_eq!(quantile(&[], 0.95), 0.);
	}
}
