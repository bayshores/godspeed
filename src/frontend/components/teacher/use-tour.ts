/** The tour: the agent's changes visited one by one, each on its page (when
 *  following, or when the learner or the agent asked) with its item lit up.
 *  It runs between renders, so it reads the latest page and space from refs.
 *  What it lit stays lit (lit-model.ts), and while Follow waits it says why. */

import { useCallback, useEffect, useRef, useState, type RefObject } from "react";
import { useLocation, useNavigate } from "react-router";
import type { AgentAction } from "@/shared/core";
import { FAST_MS, prefersReducedMotion } from "@/frontend/components/presence";
import { useSpaces } from "@/frontend/components/space-context";
import type { LessonPresence } from "./teacher-context";
import { STEP_MS, nextStep, targetKey } from "./tour";
import { followMoves, followPause, followVisits, moveWaits, OPEN_SHEET_EVENT, openWaits, safePage, samePlace, sheetDeadline, spaceScopedPage, type FollowEvent, type FollowPause, type FollowState } from "./follow";
import { dialogOpen, isInView, learnerDialogOpen, pickTarget, sleep, targetElements, waitForTarget } from "./dom";
import { dropLeft, letGo, lightUp, type Lit } from "./lit-model";

/** Follow waits, and why; `waiting` is the change it waits to show on another page. */
export interface TourPause {
	why: FollowPause;
	waiting: AgentAction | null;
}

/** Where the learner stood before Follow auto-moved the window. */
export interface ReturnPlace {
	path: string;
	spaceId: string | null;
}

/** The lit marks: lighting keys on the page shown, and letting marks go (they fade, then leave). */
function useLit(pathname: string) {
	const [lit, setLit] = useState<Lit>(new Map());
	const light = useCallback((keys: string[], page: string) => setLit((l) => lightUp(l, keys, page)), []);
	const release = useCallback((keep: Parameters<typeof letGo>[1]) => setLit((l) => letGo(l, keep)), []);
	// Another page: the marks lit elsewhere go.
	useEffect(() => release((_, mark) => mark.page === pathname), [pathname, release]);
	const leaving = [...lit.values()].some((m) => m.leaving);
	useEffect(() => {
		if (!leaving) return;
		const t = setTimeout(() => setLit(dropLeft), prefersReducedMotion() ? 0 : FAST_MS);
		return () => clearTimeout(t);
	}, [leaving, lit]);
	// Clicking, tapping or focusing a lit thing lets its mark go (hovering never clears it).
	const any = [...lit.values()].some((m) => !m.leaving);
	useEffect(() => {
		if (!any) return;
		const touch = (e: Event) => {
			const key = e.target instanceof Element ? e.target.closest("[data-teacher-target]")?.getAttribute("data-teacher-target") : null;
			if (key) release((k) => k !== key);
		};
		document.addEventListener("pointerdown", touch, true);
		document.addEventListener("focusin", touch, true);
		return () => {
			document.removeEventListener("pointerdown", touch, true);
			document.removeEventListener("focusin", touch, true);
		};
	}, [any, release]);
	return { lit, light, release };
}

/** A run of visits waits this long first, so changes made together are
 *  seen together. */
const GATHER_MS = 250;

export function useTour({
	followRef,
	dispatchFollow,
	lessonRef,
	setHeld,
	stepAside,
}: {
	followRef: RefObject<FollowState>;
	dispatchFollow: (e: FollowEvent) => void;
	lessonRef: RefObject<LessonPresence | null>;
	setHeld: (change: AgentAction | null | ((held: AgentAction | null) => AgentAction | null)) => void;
	/** The teacher's panel makes room for the page the tour goes to. */
	stepAside: () => void;
}) {
	const spaces = useSpaces();
	const navigate = useNavigate();
	const { pathname } = useLocation();
	const live = useRef({ pathname, spaces, navigate });
	live.current = { pathname, spaces, navigate };
	const alive = useRef(true);
	useEffect(() => {
		alive.current = true;
		return () => {
			alive.current = false;
		};
	}, []);

	const { lit, light, release } = useLit(pathname);
	const [pause, setPause] = useState<TourPause | null>(null);
	const [returnTo, setReturnToState] = useState<ReturnPlace | null>(null);
	const returnToRef = useRef<ReturnPlace | null>(null);
	const tourMovingRef = useRef(false);
	const lastTourPlaceRef = useRef<ReturnPlace | null>(null);
	const hopCountRef = useRef(0);
	const setReturnTo = useCallback((next: ReturnPlace | null) => {
		returnToRef.current = next;
		setReturnToState(next);
	}, []);
	const clearReturn = useCallback(() => {
		setReturnTo(null);
		lastTourPlaceRef.current = null;
		hopCountRef.current = 0;
	}, [setReturnTo]);

	// Manual navigation clears the saved return place so Back only refers to the latest tour move.
	useEffect(() => {
		if (tourMovingRef.current) return;
		const saved = returnToRef.current;
		if (!saved) return;
		const hereNow = { path: pathname, activeSpace: spaces.active };
		const backHome = samePlace({ page: saved.path, spaceId: saved.spaceId }, hereNow);
		const leftTour = lastTourPlaceRef.current !== null && !samePlace({ page: lastTourPlaceRef.current.path, spaceId: lastTourPlaceRef.current.spaceId }, hereNow);
		if (backHome || leftTour) clearReturn();
	}, [pathname, spaces.active, clearReturn]);

	const queue = useRef<AgentAction[]>([]);
	// Changes that go to their page whatever Follow says, each with whether
	// the learner clicked for it (an agent's open never jumps a hold).
	const forced = useRef(new Map<string, boolean>());
	const running = useRef(false);
	const here = useCallback(() => ({ path: live.current.pathname, lessonDraft: !!lessonRef.current?.draft, dialog: learnerDialogOpen() }), [lessonRef]);
	const holds = useCallback(() => openWaits(here()), [here]);

	// asked: the learner clicked to go there, so unsent text doesn't hold it.
	// False when the window held it, so there is nothing to light up.
	// opened: the teacher opened the page, or the learner clicked to go there.
	const showPage = useCallback(
		async (dest: { page: string; spaceId: string | null }, holdAction: AgentAction | null, asked: boolean, opened: boolean): Promise<boolean> => {
			const page = safePage(dest.page);
			if (!page) return true;
			const { pathname: path, spaces: space, navigate: nav } = live.current;
			const herePlace = { path, activeSpace: space.active };
			if (!asked && !samePlace({ page, spaceId: dest.spaceId }, herePlace) && moveWaits(here(), opened)) {
				if (holdAction) setHeld(holdAction);
				return false;
			}
			const moves = followMoves({ page, spaceId: dest.spaceId }, { path, activeSpace: space.active, lessonDraft: !!lessonRef.current?.draft, asked });
			const moving = !!(moves.switchSpace || moves.go);
			if (moving && !asked) {
				if (!returnToRef.current) setReturnTo({ path, spaceId: space.active });
				tourMovingRef.current = true;
				lastTourPlaceRef.current = { path: moves.go ?? path, spaceId: moves.switchSpace ? moves.switchSpace.to : space.active };
			}
			try {
				if (moves.switchSpace) space.setActive(moves.switchSpace.to);
				if (moves.go) {
					const replace = !asked && hopCountRef.current > 0;
					nav(moves.go, replace ? { replace: true } : undefined);
					if (!asked) hopCountRef.current++;
					const end = Date.now() + 4000;
					while (live.current.pathname !== moves.go && Date.now() < end && alive.current) await sleep(60);
					await sleep(200);
				} else if (moves.switchSpace) {
					await sleep(120);
				}
			} finally {
				tourMovingRef.current = false;
			}
			return true;
		},
		[here, lessonRef, setHeld, setReturnTo],
	);

	// The learner clicked to go to a change: it goes at once, whatever Follow waits for.
	const clicked = useCallback(() => [...forced.current.values()].some(Boolean), []);
	const waitUntilFollowReady = useCallback(async () => {
		for (;;) {
			const dialog = dialogOpen();
			const why = followPause(followRef.current, dialog, Date.now());
			if (!alive.current || why === null || clicked()) break;
			if (dialog) dispatchFollow({ type: "busy", at: Date.now(), why: "dialog" });
			const herePlace = { path: live.current.pathname, activeSpace: live.current.spaces.active };
			const waiting = queue.current.find((a) => safePage(a.page) !== null && !samePlace(a, herePlace)) ?? null;
			setPause((p) => (p?.why === why && p.waiting === waiting ? p : { why, waiting }));
			await sleep(250);
		}
		setPause(null);
	}, [dispatchFollow, followRef, clicked]);

	// One change: its page (when following or `go`), then its item lit up.
	const visit = useCallback(
		async (action: AgentAction, go: boolean, asked: boolean) => {
			const following = go || followRef.current.on;
			// The lesson you are reading: the reply is right here.
			if (!go && action.page.startsWith("/chat/") && action.page === live.current.pathname) return;
			if (following && !(await showPage(action, action, asked, go))) return;
			// A removed item is gone from the DOM, so don't stall waiting for it to appear.
			if (action.removed) {
				await sleep(STEP_MS);
				return;
			}
			const els = await waitForTarget(action.target, following ? 4000 : 1200, () => alive.current);
			const el = pickTarget(els);
			if (el && following && !isInView(el)) {
				el.scrollIntoView({ block: "center", behavior: prefersReducedMotion() ? "auto" : "smooth" });
				await sleep(prefersReducedMotion() ? 60 : 450);
			}
			if (els.length > 0 && action.target) light([targetKey(action.target)], live.current.pathname);
			await sleep(STEP_MS);
		},
		[showPage, followRef, light],
	);

	// Many changes at once (or multiple deadlines in one space): one destination page, scrolled and lit together.
	const burst = useCallback(
		async (actions: AgentAction[], page: string, spaceId: string | null) => {
			const last = actions.at(-1) ?? null;
			const holdAction = last ? { ...last, page, spaceId } : null;
			const following = followRef.current.on;
			if (following && !(await showPage({ page, spaceId }, holdAction, false, false))) return;
			const firstTarget = actions.find((a) => a.target && !a.removed)?.target ?? null;
			if (firstTarget) await waitForTarget(firstTarget, following ? 2500 : 800, () => alive.current);
			else await sleep(200);
			const shownKeys: string[] = [];
			let firstEl: HTMLElement | null = null;
			for (const a of actions) {
				if (!a.target || a.removed) continue;
				const els = targetElements(a.target);
				if (els.length > 0) {
					shownKeys.push(targetKey(a.target));
					if (!firstEl) firstEl = pickTarget(els);
				}
			}
			if (firstEl && following && !isInView(firstEl)) {
				firstEl.scrollIntoView({ block: "center", behavior: prefersReducedMotion() ? "auto" : "smooth" });
				await sleep(prefersReducedMotion() ? 60 : 450);
			}
			if (shownKeys.length > 0) light(shownKeys, live.current.pathname);
			await sleep(STEP_MS * 2);
		},
		[showPage, followRef, light],
	);

	const run = useCallback(async () => {
		if (running.current) return;
		running.current = true;
		// Changes made together arrive a moment apart: gather them first.
		await sleep(GATHER_MS);
		try {
			for (;;) {
				if (!alive.current || (queue.current.length === 0 && forced.current.size === 0)) break;
				await waitUntilFollowReady();
				// A click (or an open) jumps the line and goes to its page; a click first.
				const [forcedId, asked] = [...forced.current].find(([, byLearner]) => byLearner) ?? [...forced.current][0] ?? [];
				if (forcedId) {
					forced.current.delete(forcedId);
					const i = queue.current.findIndex((a) => a.id === forcedId);
					const [action] = i >= 0 ? queue.current.splice(i, 1) : [];
					if (action && !asked && holds()) setHeld(action);
					else if (action) await visit(action, true, !!asked);
					continue;
				}
				const step = nextStep(queue.current);
				if (step.step === "done") break;
				if (step.step === "burst") {
					queue.current = step.rest;
					await burst(step.actions, step.page, step.spaceId);
				} else {
					queue.current = step.rest;
					await visit(step.action, false, false);
				}
			}
		} finally {
			running.current = false;
		}
	}, [burst, visit, waitUntilFollowReady, holds, setHeld]);

	/** A change the agent made: queued for the tour, or held when it opens a page while the window holds. */
	const take = (action: AgentAction) => {
		if (!followVisits(action)) return;
		if (action.open) {
			// The lesson's own deadline's cheat sheet opens beside the lesson.
			const sheet = sheetDeadline(action.page);
			if (sheet && !window.dispatchEvent(new CustomEvent(OPEN_SHEET_EVENT, { detail: sheet, cancelable: true }))) return stepAside();
			if (holds()) return setHeld(action);
			stepAside();
			setHeld(null);
			forced.current.set(action.id, false);
		}
		queue.current.push(action);
		void run();
	};

	/** The learner's "Go to": that change's page now. */
	const go = useCallback(
		(action: AgentAction) => {
			stepAside();
			setHeld((h) => (h?.id === action.id ? null : h));
			// Not queued twice if it is still waiting.
			queue.current = [...queue.current.filter((a) => a.id !== action.id), action];
			forced.current.set(action.id, true);
			void run();
		},
		[run, stepAside, setHeld],
	);

	/** Return to where the learner was before Follow moved the window. */
	const goBack = useCallback(() => {
		const dest = returnToRef.current;
		if (!dest) return;
		clearReturn();
		const { pathname: path, spaces: space, navigate: nav } = live.current;
		if (spaceScopedPage(dest.path) && dest.spaceId !== space.active) space.setActive(dest.spaceId);
		if (dest.path !== path) nav(dest.path);
	}, [clearReturn]);

	/** A new round of work: every mark goes. */
	const clearLit = useCallback(() => release(() => false), [release]);

	return { take, go, pause, lit, clearLit, returnTo, goBack, clearReturn };
}
