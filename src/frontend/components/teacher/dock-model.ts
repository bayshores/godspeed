/**
 * The teacher's panel: how wide it is beside the strip, and how far it
 * pushes the page left. Pure.
 */
import type { PaneBounds } from "@/frontend/components/ui/pane-width-model";
import { isAskPage } from "./ask-place";

/** A page with its own box for the teacher (a lesson, a cheat sheet, the Ask page): the one place to type there, and
 *  the page itself shows the teacher's work. */
export function hasOwnBox(path: string): boolean {
	return /^\/chat\//.test(path) || /^\/space\/deadline\/[^/]+\/cheat-sheet/.test(path) || isAskPage(path);
}

/** Focused workspaces (lessons, mocks, cheat sheets, and the Ask page): Follow's slip stays hidden
 *  here and automatic Follow edits wait as a "Go to" offer instead of pulling the learner away. */
export function isFocusedPage(path: string): boolean {
	return hasOwnBox(path) || path.startsWith("/space/mock/");
}

/** The panel's width: the learner drags its left edge. It opens as wide as a list of short rows needs. */
export const PANEL_WIDTH: PaneBounds = { initial: 420, min: 360, max: 900 };
/** Below this the panel takes the whole width. */
const DOCK_FULL_BELOW = 640;
/** The page is never pushed narrower than this; the panel covers it instead. */
const MIN_PAGE = 480;

/** Reads a `--lh-*-dock-push` CSS length on `<html>` as pixels (0 when unset). */
export function readDockPush(varName: string): number {
	const raw =
		document.documentElement.style.getPropertyValue(varName).trim() ||
		(typeof getComputedStyle === "function" ? getComputedStyle(document.documentElement).getPropertyValue(varName).trim() : "");
	const n = Number.parseFloat(raw);
	return Number.isFinite(n) && n > 0 ? n : 0;
}

/**
 * The open docked panel's width and how far it pushes the page, in the room
 * left of the strip (`roomWidth`; `pageWidth` is the page's part of it minus
 * any opposite dock's active push). Runs from the top bar to the window's
 * bottom, as wide as `wanted`, narrower when the page would drop under 480;
 * a page with no room for even `minWidth` is covered instead. A narrow window
 * gets the panel across all its room.
 */
export function panelLayout(roomWidth: number, pageWidth: number, wanted: number, minWidth = PANEL_WIDTH.min): { width: number; push: number } {
	if (roomWidth < DOCK_FULL_BELOW) return { width: roomWidth, push: 0 };
	const room = pageWidth - MIN_PAGE;
	if (room < minWidth) return { width: Math.min(wanted, roomWidth), push: 0 };
	const width = Math.min(wanted, room);
	return { width, push: width };
}
