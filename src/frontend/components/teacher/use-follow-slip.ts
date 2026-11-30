/** Follow's slip, kept for the window (TeacherProvider owns it): the round's steps and chatId,
 *  kept through its "Done" and while its list is open, the clock that lets "Done" leave, and
 *  whether its list is open. follow-slip-model.ts decides the rest. */
import { useCallback, useEffect, useMemo, useState } from "react";
import type { AgentAction, TeacherWork } from "@/shared/core";
import { slipView, type SlipView } from "./follow-slip-model";
import type { TourPause } from "./use-tour";
import { roundTimeline } from "./timeline-model";

interface Kept {
	since: string;
	chatId: string | null;
	steps: TeacherWork["steps"];
	/** When the round was seen to end. */
	endedAt: number | null;
}

export interface FollowSlip {
	view: SlipView;
	/** The Ask page chat whose round this slip shows (for Stop and Read). */
	chatId: string | null;
	/** Shown since the window's first read of the round: it is simply there, nothing moves. */
	still: boolean;
	open: boolean;
	setOpen: (open: boolean) => void;
}

export function useFollowSlip(i: {
	work: TeacherWork | null;
	recent: readonly AgentAction[];
	pause: TourPause | null;
	offer: AgentAction | null;
	path: string;
	panelShut: boolean;
}): FollowSlip | null {
	const { work, recent, pause, offer, path, panelShut } = i;
	const live = !!work?.live;
	const [kept, setKept] = useState<Kept | null>(null);
	if (live && work?.since && (kept?.since !== work.since || kept.chatId !== work.chatId || kept.steps !== work.steps || kept.endedAt !== null)) {
		setKept({ since: work.since, chatId: work.chatId, steps: work.steps, endedAt: null });
	}
	useEffect(() => {
		if (work && !work.live && kept && kept.endedAt === null) setKept({ ...kept, endedAt: Date.now() });
	}, [work, kept]);

	// Keep merging agent-action changes from `recent` during the Done window so a final change arriving
	// moments after `teacher-work` ended is never missed.
	const rows = useMemo(
		() => (kept ? roundTimeline({ live: true, since: kept.since, chatId: kept.chatId, writing: false, steps: kept.steps }, recent) : []),
		[kept, recent],
	);

	const [open, setOpenState] = useState(false);
	const [now, setNow] = useState(() => Date.now());
	const newest = rows.at(-1)?.id;
	useEffect(() => setNow(Date.now()), [newest, live, pause]);
	const view = useMemo(
		() =>
			slipView({
				path,
				panelShut,
				live,
				writing: !!work?.writing,
				rows,
				endedAt: kept?.endedAt ?? null,
				pause,
				offer,
				open,
				now,
			}),
		[path, panelShut, live, work?.writing, rows, kept?.endedAt, pause, offer, open, now],
	);
	const [still, setStill] = useState(true);
	if (still && work !== null && view === null) setStill(false);
	const changesAt = view?.changesAt ?? null;
	useEffect(() => {
		if (changesAt === null) return;
		const t = setTimeout(() => setNow(Date.now()), Math.max(0, changesAt - Date.now()));
		return () => clearTimeout(t);
	}, [changesAt]);
	// Gone, its list is shut for next time.
	const shown = view !== null;
	useEffect(() => {
		if (!shown) setOpenState(false);
	}, [shown]);
	const setOpen = useCallback((next: boolean) => {
		setOpenState(next);
		setNow(Date.now());
	}, []);
	const chatId = kept?.chatId ?? null;
	return useMemo(() => (view ? { view, chatId, still, open, setOpen } : null), [view, chatId, still, open, setOpen]);
}
