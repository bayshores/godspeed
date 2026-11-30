/** A resizable pane's width rules: its default and the range a drag may reach. */
export interface PaneBounds {
	initial: number;
	min: number;
	max: number;
}

export function clampWidth(width: number, { min, max }: PaneBounds): number {
	return Math.round(Math.min(max, Math.max(min, width)));
}

/** A stored width, or the default when it is missing or not a number. */
export function storedWidth(raw: string | null, bounds: PaneBounds): number {
	const n = raw ? Number(raw) : NaN;
	return Number.isFinite(n) ? clampWidth(n, bounds) : bounds.initial;
}

/** Which edge of the pane the handle sits on: "left" for a right-docked pane, "right" for a left-docked one. */
export type HandleSide = "left" | "right";

/**
 * The width while dragging. A left-edge handle widens the pane as the
 * pointer moves left; a right-edge handle widens it as the pointer moves right.
 */
export function draggedWidth(startWidth: number, startX: number, x: number, bounds: PaneBounds, side: HandleSide = "left"): number {
	const delta = side === "left" ? startX - x : x - startX;
	return clampWidth(startWidth + delta, bounds);
}

/** How far one arrow press moves a pane's border (px). */
const KEY_STEP = 16;

/**
 * The width after a key on the handle, or null when the key isn't one of
 * its keys. The arrows move the border the way they point; Home and End
 * jump to the narrowest and widest.
 */
export function keyedWidth(width: number, key: string, bounds: PaneBounds, side: HandleSide = "left"): number | null {
	if (key === "Home") return bounds.min;
	if (key === "End") return bounds.max;
	if (key !== "ArrowLeft" && key !== "ArrowRight") return null;
	const growKey = side === "left" ? "ArrowLeft" : "ArrowRight";
	return clampWidth(width + (key === growKey ? KEY_STEP : -KEY_STEP), bounds);
}
