/**
 * Pure presentation helpers for workspace proposals and Plan Cards.
 */
import type { WaitingFileItem, WeightTier } from "@/shared/core";
import type { ChipTone } from "@/frontend/components/ui/chip";
import { plural } from "@/frontend/lib/plural";

/** Weight badge label. */
export function weightTitle(tier: WeightTier): string {
	return tier === "heavy" ? "Heavy" : tier === "medium" ? "Medium" : "Light";
}

/** Weight badge tone in the existing chip palette. */
export function weightTone(tier: WeightTier): ChipTone {
	return tier === "heavy" ? "hints" : tier === "medium" ? "lit" : "well";
}

/** Compact rough token string for live selection recalculations ("<1k", "~3.5k", "~38k"). */
export function formatApproxTokens(tokens: number): string {
	if (tokens < 1_000) return "<1k";
	if (tokens < 10_000) {
		const halfK = Math.round(tokens / 500);
		const whole = Math.floor(halfK / 2);
		return halfK % 2 === 1 ? `~${whole}.5k` : `~${whole}k`;
	}
	return `~${Math.round(tokens / 1_000)}k`;
}

/** Summarizes the learner's current checkbox selection on a waiting-files proposal. */
export function summarizeSelectedFiles(files: readonly WaitingFileItem[], uncheckedIds: ReadonlySet<string>) {
	let selectedCount = 0;
	let selectedTokens = 0;
	for (const file of files) {
		if (uncheckedIds.has(file.id)) continue;
		selectedCount += 1;
		selectedTokens += file.estimatedTokens;
	}
	const skippedCount = files.length - selectedCount;
	const noneSelected = selectedCount === 0;
	const tokenText = formatApproxTokens(selectedTokens);
	const primaryLabel = noneSelected
		? "Keep searchable (0 tokens)"
		: selectedCount === files.length
			? `Read into graph (${tokenText})`
			: `Read ${selectedCount}, keep ${skippedCount} searchable (${tokenText})`;
	return { noneSelected, primaryLabel };
}

/** Toggles one id in a selection set, returning a new set. */
export function toggleInSet(prev: ReadonlySet<string>, id: string): ReadonlySet<string> {
	const next = new Set(prev);
	if (!next.delete(id)) next.add(id);
	return next;
}

/** "1 update waiting" / "3 updates waiting". */
export function waitingUpdatesLabel(count: number): string {
	return `${plural(count, "update")} waiting`;
}
