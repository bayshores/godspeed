/**
 * The teacher's visits. Pure.
 *
 * With Follow on, each change the agent makes is shown about STEP_MS
 * apart: its page opens and the changed item lights up. When more than
 * BURST_LIMIT are waiting, every waiting item lights up at once instead.
 */
import type { AgentAction } from "@/shared/core";

import { safePage, sheetDeadline } from "./follow";

/** One visit, start to start. */
export const STEP_MS = 600;
/** More waiting than this lights up together. */
export const BURST_LIMIT = 5;

type TourStep =
	| { step: "visit"; action: AgentAction; rest: AgentAction[] }
	| { step: "burst"; actions: AgentAction[]; page: string; spaceId: string | null; rest: AgentAction[] }
	| { step: "done" };

/** A deadline edit/add whose own page is `/space/deadline/<id>` (not a cheat sheet or removal). */
function isDeadlineItem(a: AgentAction): boolean {
	return !a.open && !a.removed && a.spaceId !== null && a.target?.kind === "deadline" && a.page.startsWith("/space/deadline/") && sheetDeadline(a.page) === null;
}

/** Pick the single page that shows the most actions in a burst (tie-broken by newest). */
function burstDestination(actions: readonly AgentAction[]): { page: string; spaceId: string | null } {
	const last = actions.at(-1)!;
	// Multiple deadline items in the same space belong on the Deadlines list so all light up together.
	const deadlineSpaces = new Map<string, number>();
	for (const a of actions) {
		if (isDeadlineItem(a) && a.spaceId) deadlineSpaces.set(a.spaceId, (deadlineSpaces.get(a.spaceId) ?? 0) + 1);
	}
	const counts = new Map<string, { count: number; page: string; spaceId: string | null }>();
	for (const a of actions) {
		const page = safePage(a.page);
		if (!page) continue;
		const key = `${a.spaceId ?? ""}|${page}`;
		const prev = counts.get(key);
		counts.set(key, { count: (prev?.count ?? 0) + 1, page, spaceId: a.spaceId });
	}
	let best: { count: number; page: string; spaceId: string | null } = { count: 0, page: last.page, spaceId: last.spaceId };
	for (const entry of counts.values()) {
		if (entry.count >= best.count) best = entry;
	}
	for (const [spaceId, count] of deadlineSpaces) {
		if (count >= 2 && count >= best.count) best = { count, page: "/space/deadlines", spaceId };
	}
	return { page: best.page, spaceId: best.spaceId };
}

/** What to do with the waiting actions (oldest first). */
export function nextStep(queue: readonly AgentAction[]): TourStep {
	if (queue.length === 0) return { step: "done" };
	if (queue.length > BURST_LIMIT) {
		const dest = burstDestination(queue);
		return { step: "burst", actions: [...queue], page: dest.page, spaceId: dest.spaceId, rest: [] };
	}
	const [first, ...rest] = queue as [AgentAction, ...AgentAction[]];
	// Two or more consecutive deadline edits in one space: jump once to Deadlines instead of flipping per-deadline pages.
	if (isDeadlineItem(first)) {
		let end = 1;
		while (end < queue.length && isDeadlineItem(queue[end]!) && queue[end]!.spaceId === first.spaceId) end++;
		if (end >= 2) {
			return { step: "burst", actions: queue.slice(0, end), page: "/space/deadlines", spaceId: first.spaceId, rest: queue.slice(end) };
		}
	}
	return { step: "visit", action: first, rest };
}

const PAST: Record<string, string> = {
	Adding: "Added",
	Changing: "Changed",
	Closing: "Closed",
	Creating: "Created",
	Linking: "Linked",
	Marking: "Marked",
	Moving: "Moved",
	Reading: "Read",
	Removing: "Removed",
	Reopening: "Reopened",
	Replying: "Replied",
	Starting: "Started",
	Unlinking: "Unlinked",
	Updating: "Updated",
};

/** The first word of a label ("Adding HW 5" → "Adding"). */
function verbOf(label: string): string {
	return label.trim().split(/\s+/)[0] ?? "";
}

/** A change as done, for Recent ("Adding HW 5" → "Added HW 5"). */
export function pastLabel(label: string): string {
	const verb = verbOf(label);
	const past = PAST[verb];
	return past ? `${past}${label.trim().slice(verb.length)}` : label;
}

/** The target's attribute value ("deadline:ddl_1"). */
export function targetKey(target: NonNullable<AgentAction["target"]>): string {
	return `${target.kind}:${target.id}`;
}
