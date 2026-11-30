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

/**
 * The open panel's width and how far it pushes the page left, in the
 * room left of the strip (`roomWidth`; `pageWidth` is the page's part of
 * it). It runs from the top bar to the window's bottom, as wide as
 * `wanted`, and pushes the page by that much, narrower when the page
 * would drop under 480; a page with no room for even the narrowest panel
 * is covered instead. A narrow window gets the panel across all its room.
 */
export function panelLayout(roomWidth: number, pageWidth: number, wanted: number): { width: number; push: number } {
	if (roomWidth < DOCK_FULL_BELOW) return { width: roomWidth, push: 0 };
	const room = pageWidth - MIN_PAGE;
	if (room < PANEL_WIDTH.min) return { width: Math.min(wanted, roomWidth), push: 0 };
	const width = Math.min(wanted, room);
	return { width, push: width };
}
