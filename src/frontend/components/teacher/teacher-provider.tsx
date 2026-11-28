/**
 * The teacher: one provider in the app shell.
 *
 *  - Follow: every "agent-action" event is a change the teacher
 *    made. With Follow on, the window goes to the change's page and the
 *    changed item (data-teacher-target) lights up (tour.ts paces it) and
 *    stays lit (lit-model.ts: one style rule per mark, drawn here). On by
 *    default; the learner turns it on and off, and the status line says
 *    what the agent is doing (follow-status.ts).
 *  - The round: what the teacher reads and changes while it works
 *    (use-teacher-work.ts, timeline-model.ts), which Follow's slip shows at
 *    the page's foot (use-follow-slip.ts, follow-slip.tsx).
 *  - Opens: a change marked `open` (a page the agent opened, a lesson
 *    the learner asked for) goes there with Follow off too. While the
 *    window holds (unsent lesson text, a mock, a dialog) it waits as a
 *    held "Go to" instead; a newer open replaces it.
 *  - The panel (use-teacher-panel.ts): Activity (teacher-activity.tsx),
 *    what the teacher does and did. It stays open across pages. A page
 *    key that hands the teacher a line (ask) opens it; it closes when a
 *    lesson reply starts or a page that shows the teacher's work itself
 *    opens.
 *  - The Ask page's chats (use-talk-chats.ts), and of those the ones the
 *    teacher works in, waits in or has answered while their page is shut
 *    (asked-model.ts), which Activity lists.
 *
 * The name is the learner's choice (Settings → General → Teacher name) and
 * only ever shown on screen.
 *
 * Each job has its own hook: Follow (use-follow.ts), the recent changes and
 * what the strip's peek offers from them (use-recent-actions.ts), the tour
 * (use-tour.ts), the round and its slip, and the panel. This provider joins
 * them into one context.
 */

import { useCallback, useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { createPortal } from "react-dom";
import { useLocation } from "react-router";
import { useServerEvent } from "@/frontend/components/server-events";
import { useDoneSound } from "./use-done-sound";
import { useTurnsRunning } from "@/frontend/components/turns-running";
import { useActivity } from "@/frontend/components/activity-dock";
import { useSpaces } from "@/frontend/components/space-context";
import { usePresence } from "@/frontend/components/presence";
import { useSettings } from "@/frontend/components/settings-context";
import { useGuardedAction } from "@/frontend/components/use-guarded-action";
import { useWindowPage } from "@/frontend/components/teacher/use-window-page";
import { useAskingLessons } from "@/frontend/components/strip/use-asking-lessons";
import { TeacherPanel } from "./teacher-panel";
import { TeacherContext, useTeacher, type Asked, type TeacherApi, type LessonPresence } from "./teacher-context";
import { useTeacherPanel } from "./use-teacher-panel";
import { useTalkChats } from "./use-talk-chats";
import { askChat } from "./ask-place";
import { askedRows } from "./asked-model";
import { hasOwnBox } from "./dock-model";
import { agentDoing } from "./follow-status";
import { askInNewChat } from "./new-chat";
import { useAskable } from "./setup-foot";
import { useRepliedChats } from "./use-replied-chats";
import { useFollow } from "./use-follow";
import { useRecentActions } from "./use-recent-actions";
import { useTour } from "./use-tour";
import { useTeacherWork } from "./use-teacher-work";
import { roundTimeline } from "./timeline-model";
import { useFollowSlip } from "./use-follow-slip";
import { litRules } from "./lit-model";

// Most of the app reads the teacher from here.
export { useTeacher };

/** A lesson screen reports whether the teacher is working on it, and
 *  whether the learner has unsent text (Follow then stays on the lesson). */
export function useTeacherLesson(working: boolean, draft: boolean): void {
	const api = useTeacher();
	const set = api?.setLesson;
	useEffect(() => {
		set?.({ working, draft });
	}, [set, working, draft]);
	useEffect(() => () => set?.(null), [set]);
}

export function TeacherProvider({ children }: { children: ReactNode }) {
	const name = useSettings().teacherName;
	const turnsRunning = useTurnsRunning();
	const { feed } = useActivity();
	const spaces = useSpaces();
	const { pathname } = useLocation();
	useWindowPage(pathname, spaces.active);

	const { followRef, followOn, dispatchFollow, setFollow } = useFollow();

	// ── the lesson screen ──
	const [lesson, setLessonState] = useState<LessonPresence | null>(null);
	const setLesson = useCallback((p: LessonPresence | null) => {
		setLessonState((prev) => (prev === p || (prev && p && prev.working === p.working && prev.draft === p.draft) ? prev : p));
	}, []);
	const lessonRef = useRef(lesson);
	lessonRef.current = lesson;

	const { recent, add, offer, held, setHeld } = useRecentActions(followOn, pathname);

	// ── the chats and the panel ──
	const chats = useTalkChats();
	const asking = useAskingLessons();
	const waiting = useMemo(() => {
		const talk = new Set((chats ?? []).map((c) => c.id));
		return { lessons: asking.filter((id) => !talk.has(id)), talk: asking.find((id) => talk.has(id)) ?? null };
	}, [chats, asking]);
	const ownBox = hasOwnBox(pathname);
	const { open: panelOpen, setOpen: setPanelOpen } = useTeacherPanel(lesson?.working ?? null, ownBox);
	const shownChat = askChat(pathname);
	const replied = useRepliedChats(chats, shownChat);
	useDoneSound();
	const [panelWhole, setPanelWhole] = useState(false);
	// The panel stays while the page shows; across the whole window it gets out of the way.
	const stepAside = useCallback(() => {
		if (panelWhole) setPanelOpen(false);
	}, [panelWhole, setPanelOpen]);

	const { take, go, pause, lit, clearLit } = useTour({ followRef, dispatchFollow, lessonRef, setHeld, stepAside });

	// ── the round of work and Follow's slip ──
	const work = useTeacherWork();
	const timeline = useMemo(() => roundTimeline(work, recent), [work, recent]);
	const since = work?.since ?? null;
	useEffect(() => {
		if (since) clearLit();
	}, [since, clearLit]);
	// While Follow waits, the slip offers the change it waits to show, or else an open the window held.
	const slipPause = useMemo(() => (pause ? { why: pause.why, waiting: pause.waiting ?? held } : null), [pause, held]);
	// The open panel lists the round's steps itself.
	const slip = useFollowSlip({ follow: followOn, work, timeline, pause: slipPause, path: pathname, panelShut: !panelOpen });

	// ── what it's doing ──
	// While the slip is up it says what the teacher does, and the other places say only "Working".
	const round = work?.live ? (slip ? "Working" : (timeline.at(-1)?.text ?? "Working")) : null;
	const talkTurns = (chats ?? []).filter((c) => c.running).length;
	const inputs = useMemo(() => ({ turnsRunning, round, lesson, extractions: feed.extractions, jobs: feed.jobs, talkTurns }), [turnsRunning, round, lesson, feed.extractions, feed.jobs, talkTurns]);
	const doing = useMemo(() => agentDoing(inputs), [inputs]);
	const working = !!doing?.working || talkTurns > 0;

	useServerEvent("agent-action", (action) => {
		if (!action || typeof action.id !== "string") return;
		add(action);
		take(action);
	});

	const shown = usePresence(panelOpen);

	// One line a page key handed over: a new chat with the line as its first message.
	const canAsk = useAskable() === true;
	const { run: runAsk } = useGuardedAction();
	const [unsent, setUnsent] = useState<string | null>(null);
	const ask = useCallback(
		(line: string) => {
			setPanelOpen(true);
			void runAsk(async () => {
				const failed = await askInNewChat(line);
				setUnsent(failed === null ? null : line);
				return failed;
			});
		},
		[runAsk, setPanelOpen],
	);
	const roundChat = work?.live ? work.chatId : null;
	const asked = useMemo<Asked>(
		() => ({
			rows: askedRows(chats ?? [], waiting.talk, replied, shownChat),
			round: roundChat === null ? null : { chatId: roundChat, rows: timeline },
			unsent,
			retry: () => unsent !== null && ask(unsent),
		}),
		[chats, waiting.talk, replied, shownChat, roundChat, timeline, unsent, ask],
	);

	const spaceList = spaces.spaces;
	const spaceNameOf = useCallback((id: string | null) => (id ? (spaceList.find((c) => c.id === id)?.name ?? null) : null), [spaceList]);

	const api = useMemo<TeacherApi>(
		() => ({
			name,
			follow: followOn,
			setFollow,
			panelOpen,
			setPanelOpen,
			chats,
			waiting,
			canAsk,
			ask,
			asked,
			recent,
			doing,
			working,
			setLesson,
			go,
			slip,
			offer: held ?? offer,
			held: !!held,
			spaceNameOf,
		}),
		[name, followOn, setFollow, panelOpen, setPanelOpen, chats, waiting, canAsk, ask, asked, recent, doing, working, setLesson, go, slip, held, offer, spaceNameOf],
	);
	const marks = useMemo(() => litRules(lit, CSS.escape), [lit]);

	return (
		<TeacherContext.Provider value={api}>
			{children}
			{/* What the teacher changed stays lit: one rule per mark, so a row drawn again keeps it. */}
			{marks && <style data-testid="teacher-lit">{marks}</style>}
			{/* On the page's top layer. The strip closes it; it also closes by itself (use-teacher-panel.ts). */}
			{shown.mounted &&
				createPortal(
					<TeacherPanel name={name} state={shown.state} onWhole={setPanelWhole} />,
					document.body,
				)}
		</TeacherContext.Provider>
	);
}
