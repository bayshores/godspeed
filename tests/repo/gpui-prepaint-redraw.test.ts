/**
 * Inside GPUI `on_prepaint` / `on_children_prepainted` callbacks, the window is in
 * `DrawPhase::Prepaint`: both `window.refresh()` (`not_drawing()` is false) and `cx.notify()`
 * (`draw_phase != DrawPhase::None`) are silently dropped without dirtying the window or waking
 * the platform display link. Any layout measurement that needs another frame must call
 * `crate::motion::redraw_next_frame(window)` (which uses `window.on_next_frame`).
 */
import assert from "node:assert/strict";
import { describe, it } from "node:test";
import { rustFiles, rustTokens } from "./rust-source.ts";

const PREPAINT_METHODS = new Set(["on_prepaint", "on_children_prepainted"]);
const DROPPED_CALLS = new Set(["refresh", "notify"]);

function lineAt(text: string, at: number): number {
	let line = 1;
	for (let i = 0; i < at && i < text.length; i++) {
		if (text.charCodeAt(i) === 10) line++;
	}
	return line;
}

/** Finds `.refresh(` or `.notify(` calls directly inside `.on_prepaint(...)` or `.on_children_prepainted(...)`. */
function droppedPrepaintRedraws(text: string): string[] {
	const tokens = rustTokens(text);
	const found: string[] = [];
	for (let i = 0; i < tokens.length; i++) {
		const tok = tokens[i];
		if (tok?.text !== ".") continue;
		const method = tokens[i + 1]?.text ?? "";
		if (!PREPAINT_METHODS.has(method) || tokens[i + 2]?.text !== "(") continue;
		let depth = 0;
		for (let j = i + 2; j < tokens.length; j++) {
			const t = tokens[j]?.text;
			if (t === "(") depth++;
			else if (t === ")") {
				depth--;
				if (depth === 0) break;
			}
			const next = tokens[j + 1];
			if (t === "." && next && DROPPED_CALLS.has(next.text) && tokens[j + 2]?.text === "(") {
				found.push(`line ${lineAt(text, next.at)}: .${next.text}( inside .${method}(`);
			}
		}
	}
	return found;
}

describe("gpui prepaint redraw calls", () => {
	it("catches .refresh() and .notify() inside prepaint callbacks and ignores safe next-frame wakeups", () => {
		const sample = [
			"div().on_prepaint(|_, window, _| { window.refresh(); });",
			"div().on_children_prepainted(|_, _, cx| { cx.notify(); });",
			"div().on_children_prepainted(|_, window, _| { redraw_next_frame(window); });",
			"div().on_click(|_, window, cx| { window.refresh(); cx.notify(); });",
		].join("\n");
		assert.deepEqual(droppedPrepaintRedraws(sample), [
			"line 1: .refresh( inside .on_prepaint(",
			"line 2: .notify( inside .on_children_prepainted(",
		]);
	});

	it("never calls window.refresh() or cx.notify() directly inside prepaint callbacks in crates/app", () => {
		const found: string[] = [];
		for (const { file, text, testOnly } of rustFiles()) {
			if (testOnly || !file.startsWith("crates/app/src/")) continue;
			for (const hit of droppedPrepaintRedraws(text)) {
				found.push(`${file}: ${hit}`);
			}
		}
		assert.deepEqual(
			found,
			[],
			`Use crate::motion::redraw_next_frame(window) instead of window.refresh() or cx.notify() inside prepaint callbacks:\n${found.join("\n")}`,
		);
	});
});
