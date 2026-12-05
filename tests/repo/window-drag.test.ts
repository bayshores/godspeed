/**
 * Only crates/app/src/frame/window.rs calls gpui's `start_window_move` and `titlebar_double_click`.
 * Every draggable band or title strip goes through `frame::window::drags` so dragging always starts
 * on mouse-down with the real OS event (never in mouse-move), works across macOS/Windows/Linux, and
 * stays observable to `crates/app/src/layout_check/window_drag.rs`.
 */
import assert from "node:assert/strict";
import { describe, it } from "node:test";
import { rustFiles, rustTokens } from "./rust-source.ts";

const OWNER = "crates/app/src/frame/window.rs";
const DRAG_CALLS = new Set(["start_window_move", "titlebar_double_click"]);

/** Each direct `.start_window_move(` or `.titlebar_double_click(` call in `text`. */
function dragCalls(text: string): string[] {
	const tokens = rustTokens(text).map((token) => token.text);
	const found: string[] = [];
	tokens.forEach((token, i) => {
		const name = tokens[i + 1] ?? "";
		if (token === "." && DRAG_CALLS.has(name) && tokens[i + 2] === "(") found.push(`.${name}(`);
	});
	return found;
}

describe("window drag calls", () => {
	it("finds direct window drag calls and ignores comments and other methods", () => {
		assert.deepEqual(
			dragCalls("window.start_window_move(); window.titlebar_double_click(); window.zoom_window(); // window.start_window_move()"),
			[".start_window_move(", ".titlebar_double_click("],
		);
	});

	it("go only through frame/window.rs", () => {
		const found: string[] = [];
		for (const { file, text, testOnly } of rustFiles()) {
			if (testOnly || file === OWNER) continue;
			const own = dragCalls(text);
			if (own.length > 0) found.push(`${file}: ${own.join(" | ")}`);
		}
		assert.deepEqual(
			found,
			[],
			`Call frame::window::drags instead of invoking start_window_move/titlebar_double_click directly outside ${OWNER}:\n${found.join("\n")}`,
		);
	});
});
