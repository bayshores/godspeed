/** A rhythm gap drawn as an outline: which gaps a page draws, when one is due and where it sits among deadlines. Pure. */
import { isRhythmGap, type RhythmGap, type SpaceGap } from "@/shared/core";
import { dueAtMs } from "@/frontend/components/countdown-model";

/** The outlines among `gaps` that belong to one of `spaceIds`. */
export function outlinesIn(gaps: readonly SpaceGap[], spaceIds: readonly string[]): RhythmGap[] {
	return gaps.filter((g): g is RhythmGap => isRhythmGap(g) && spaceIds.includes(g.spaceId));
}

/** An outline is a deadline with no time: due at its day's end. */
export const gapDeadline = (gap: RhythmGap) => ({ date: gap.day });

export const gapDueMs = (gap: RhythmGap): number => dueAtMs(gapDeadline(gap));

/** A row of a list that holds deadlines and outlines. */
type Row = { kind: "deadline"; deadline: { date: string; time?: string } } | { kind: "gap"; gap: RhythmGap };

const rowDueMs = (row: Row) => (row.kind === "deadline" ? dueAtMs(row.deadline) : gapDueMs(row.gap));

/** `rows` soonest first. On the same moment an outline goes before a deadline, so the deadline added
 *  for an outline takes its place once the outline has faded; otherwise equal rows keep their order. */
export function byDueMoment<R extends Row>(rows: readonly R[]): R[] {
	return [...rows].sort((a, b) => rowDueMs(a) - rowDueMs(b) || Number(b.kind === "gap") - Number(a.kind === "gap"));
}
