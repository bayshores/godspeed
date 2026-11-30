//! Local work-weight estimation for workspace proposals: computes file page counts, rough token
//! estimates, and Light / Medium / Heavy tiers from local text with zero AI calls.

use gs_json::{Json, json};

/// Weight tiers in order, mirrored in TypeScript (`WEIGHT_TIERS` in `src/shared/core/contracts/proposals.ts`).
const WEIGHT_TIERS: [&str; 3] = ["light", "medium", "heavy"];

/// Upper bound of a "light" job in estimated tokens.
const LIGHT_MAX_TOKENS: u64 = 6_000;
/// Upper bound of a "medium" job in estimated tokens.
const MEDIUM_MAX_TOKENS: u64 = 25_000;
/// Minimum estimate per file (covers prompt + schema + topic grouping overhead).
const MIN_FILE_TOKENS: u64 = 1_000;
/// Base estimate for a space check (reading space record + deadlines + tool calls).
const BASE_CHECK_TOKENS: u64 = 2_500;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum WeightTier {
	Light,
	Medium,
	Heavy,
}

impl WeightTier {
	pub(crate) fn parse(text: &str) -> Option<WeightTier> {
		match text {
			"light" => Some(WeightTier::Light),
			"medium" => Some(WeightTier::Medium),
			"heavy" => Some(WeightTier::Heavy),
			_ => None,
		}
	}

	pub(crate) fn as_str(self) -> &'static str {
		WEIGHT_TIERS[self as usize]
	}

	fn of_tokens(tokens: u64) -> WeightTier {
		if tokens < LIGHT_MAX_TOKENS {
			WeightTier::Light
		} else if tokens <= MEDIUM_MAX_TOKENS {
			WeightTier::Medium
		} else {
			WeightTier::Heavy
		}
	}
}

/// Counts PDF pages, slides, or EPUB sections marked by `--- Page N ---` (and Slide / Section)
/// headings in locally extracted text. Returns None for plain text files without markers.
pub fn count_local_pages(text: &str) -> Option<u32> {
	let mut pages = 0u32;
	for line in text.lines() {
		let trimmed = line.trim();
		if let Some(rest) = trimmed.strip_prefix("--- ").and_then(|s| s.strip_suffix(" ---")) {
			let numbered = rest
				.strip_prefix("Page ")
				.or_else(|| rest.strip_prefix("Slide "))
				.or_else(|| rest.strip_prefix("Section "));
			if numbered.is_some_and(|n| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit())) {
				pages = pages.saturating_add(1);
			}
		}
	}
	(pages > 0).then_some(pages)
}

/// Rough token estimate to read a file's text and extract graph facts (input + chunking + output).
pub fn estimate_file_tokens(text: &str) -> u64 {
	let chars = text.chars().count() as u64;
	let base = chars.div_ceil(4).max(300);
	((base * 16) / 10).max(MIN_FILE_TOKENS)
}

/// Short rough token string ("<1k", "~3.5k", "~45k") shared by per-file and total labels.
fn format_short_tokens(tokens: u64) -> String {
	if tokens < 1_000 {
		return "<1k".to_owned();
	}
	if tokens < 10_000 {
		let half_k = (tokens + 250) / 500;
		let whole = half_k / 2;
		if half_k % 2 == 1 {
			return format!("~{whole}.5k");
		}
		return format!("~{whole}k");
	}
	let k = (tokens + 500) / 1_000;
	format!("~{k}k")
}

/// Formats a rough token count for the learner ("~800 tokens", "~3.5k tokens", "~45k tokens").
fn format_token_count(tokens: u64) -> String {
	if tokens < 1_000 {
		return format!("~{tokens} tokens");
	}
	format!("{} tokens", format_short_tokens(tokens))
}

/// Per-file size label shown beside each waiting file ("12 pages · ~4k" or "~1.5k").
pub fn file_size_label(pages: Option<u32>, tokens: u64) -> String {
	let short = format_short_tokens(tokens);
	match pages.filter(|p| *p > 0) {
		Some(p) => format!("{} · {short}", plural(p as usize, "page", "pages")),
		None => short,
	}
}

fn plural(n: usize, one: &str, many: &str) -> String {
	if n == 1 { format!("1 {one}") } else { format!("{n} {many}") }
}

/// Weight object for a batch of waiting study files: `{ tier, label }`.
pub fn files_weight_json(file_count: usize, total_pages: u32, total_tokens: u64) -> Json {
	let tier = WeightTier::of_tokens(total_tokens);
	let files = plural(file_count, "file", "files");
	let tokens = format_token_count(total_tokens);
	let label = if total_pages > 0 {
		let pages = plural(total_pages as usize, "page", "pages");
		format!("{files}, {pages}, {tokens}")
	} else {
		format!("{files}, {tokens}")
	};
	json!({ "tier": tier.as_str(), "label": label })
}

/// Weight object for a space check proposal: `{ tier, label }`.
pub fn check_weight_json(reason_count: usize, extra_tokens: u64) -> Json {
	let total = BASE_CHECK_TOKENS.saturating_add(extra_tokens);
	let tier = WeightTier::of_tokens(total);
	let items = plural(reason_count.max(1), "item", "items");
	let label = format!("{items}, {}", format_token_count(total));
	json!({ "tier": tier.as_str(), "label": label })
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn tiers_follow_token_cutoffs() {
		assert_eq!(WeightTier::of_tokens(1_000), WeightTier::Light);
		assert_eq!(WeightTier::of_tokens(5_999), WeightTier::Light);
		assert_eq!(WeightTier::of_tokens(6_000), WeightTier::Medium);
		assert_eq!(WeightTier::of_tokens(25_000), WeightTier::Medium);
		assert_eq!(WeightTier::of_tokens(25_001), WeightTier::Heavy);
	}

	#[test]
	fn page_markers_count_pages_slides_and_sections() {
		assert_eq!(count_local_pages("Just plain markdown."), None);
		assert_eq!(count_local_pages("--- Page 1 ---\nHi\n--- Page 2 ---\nBye"), Some(2));
		assert_eq!(count_local_pages("--- Slide 1 ---\nA\n--- Slide 2 ---\nB\n--- Slide 3 ---\nC"), Some(3));
		assert_eq!(count_local_pages("--- Page x ---\nnot numbered"), None);
	}

	#[test]
	fn token_formatting_stays_readable() {
		assert_eq!(format_token_count(650), "~650 tokens");
		assert_eq!(format_token_count(2_000), "~2k tokens");
		assert_eq!(format_token_count(3_400), "~3.5k tokens");
		assert_eq!(format_token_count(45_200), "~45k tokens");
		assert_eq!(file_size_label(Some(12), 4_000), "12 pages · ~4k");
		assert_eq!(file_size_label(Some(1), 800), "1 page · <1k");
		assert_eq!(file_size_label(None, 1_500), "~1.5k");
	}

	#[test]
	fn files_and_check_weights_format_clean_labels() {
		let files = files_weight_json(4, 94, 38_000);
		assert_eq!(files, json!({ "tier": "heavy", "label": "4 files, 94 pages, ~38k tokens" }));
		let plain = files_weight_json(1, 0, 2_400);
		assert_eq!(plain, json!({ "tier": "light", "label": "1 file, ~2.5k tokens" }));
		let check = check_weight_json(2, 3_000);
		assert_eq!(check, json!({ "tier": "light", "label": "2 items, ~5.5k tokens" }));
	}
}
