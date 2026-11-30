/**
 * Follow's slip at the page's foot: whether it shows and what its one line says while the
 * teacher works. Pure.
 *
 * It shows while the teacher's round of work is live (whether Follow is on or off), and for
 * DONE_MS after the round ends ("Done, 6 steps"), longer while its list is open. Never on a
 * lesson, a mock, a cheat sheet or the Ask page (they show their own wait), and never while the
 * teacher's panel is open, whose Activity lists the round's steps.
 */
import type { AgentAction } from "@/shared/core";
import { plural } from "@/frontend/lib/plural";
import { isFocusedPage } from "./dock-model";
import type { FollowPause } from "./follow";
import type { TimelineRow } from "./timeline-model";

/** An ended round says "Done" this long, then the slip leaves (unless its list is open). */
export const DONE_MS = 8000;

/** The mark before the words: the pencil that writes, the pencil at rest, or a check. */
type SlipMark = "live" | "still" | "done";

export interface SlipView {
	line: string;
	mark: SlipMark;
	/** "4 steps" at the line's end; null when the line says it, or with nothing yet. */
	count: string | null;
	/** The change on another page/space to offer "Go to" for (while paused, or with Follow off). */
	waiting: AgentAction | null;
	paused: boolean;
	/** What its list shows, oldest first: every row but the one the line says, each done. */
	past: readonly TimelineRow[];
	/** When the line changes by itself next (ms since the epoch), or null. */
	changesAt: number | null;
}

const PAUSE_LINE: Record<FollowPause, string> = {
	type: "Paused while you type",
	dialog: "Paused while this is open",
};

/** The pages the slip may show on: not a lesson, a mock, a cheat sheet or the Ask page. */
export function slipPlace(path: string): boolean {
	return !isFocusedPage(path);
}

export function slipView(i: {
	path: string;
	/** The teacher's panel is shut. */
	panelShut: boolean;
	live: boolean;
	/** The server reports the teacher started streaming reply text after its latest step. */
	writing: boolean;
	rows: readonly TimelineRow[];
	/** When the round was seen to end; null while it is live. */
	endedAt: number | null;
	/** Follow waits for the learner; `waiting` is the change it would show. */
	pause: { why: FollowPause; waiting: AgentAction | null } | null;
	/** A fresh agent change on another page/space while Follow is off, or a held open. */
	offer: AgentAction | null;
	/** The learner opened its list. */
	open: boolean;
	now: number;
}): SlipView | null {
	if (!i.panelShut || !slipPlace(i.path)) return null;
	const steps = plural(i.rows.length, "step");
	const base = { past: i.rows, waiting: i.offer, paused: false };
	if (!i.live) {
		const ended = i.endedAt ?? i.now;
		if (i.rows.length === 0 || (!i.open && i.now - ended >= DONE_MS)) return null;
		return { ...base, line: `Done, ${steps}`, mark: "done", count: null, changesAt: i.open ? null : ended + DONE_MS };
	}
	const count = i.rows.length > 0 ? steps : null;
	if (i.pause) return { ...base, line: PAUSE_LINE[i.pause.why], mark: "still", count, waiting: i.pause.waiting, paused: true, changesAt: null };
	if (i.writing) return { ...base, line: "Writing reply", mark: "live", count, changesAt: null };
	const newest = i.rows.at(-1);
	if (newest) return { ...base, line: newest.text, mark: "live", count, past: i.rows.slice(0, -1), changesAt: null };
	return { ...base, line: "Thinking", mark: "live", count, changesAt: null };
}
