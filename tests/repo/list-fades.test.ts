/**
 * A list held to a part of its dialog, pop-up or panel (a scrolling box with a most height, or one
 * that gives way to what stands beside it) fades where it is cut (`kit/scroll_edges.rs`): a flat
 * cut looks like the list's end. A box that fills its page (`size_full`, `flex_1`) is no such list.
 */
import assert from "node:assert/strict";
import { describe, it } from "node:test";
import { appSources, readAppCode, rustFunctions, rustTokens } from "./rust-source.ts";

const APP = "crates/app/src/";

/** The functions of `text` that hold more scrolling lists than they draw fades. */
function unfaded(text: string, code: string): string[] {
	return rustFunctions(rustTokens(text, code)).flatMap(({ name, body }) => {
		const calls = (wanted: RegExp) => body.filter((token, i) => wanted.test(token.text) && body[i + 1]?.text === "(").length;
		const held = calls(/^(max_h|flex_shrink|flex_shrink_1)$/) > 0;
		return held && calls(/^overflow_y_scroll$/) > calls(/_fades(_past)?$/) ? [name] : [];
	});
}

describe("a list held short in a dialog, a pop-up or a panel", () => {
	it("fades where it is cut", () => {
		const breaches = appSources()
			.filter(({ file }) => file.startsWith(APP))
			.flatMap(({ file, text, code }) => unfaded(text, code).map((name) => `${file}: ${name}`));
		assert.deepEqual(breaches, [], "Give each list its edge fades (`with_panel_fades`, `under_panel_fades`, `under_tile_fades` or another of kit/scroll_edges.rs)");
	});

	it("is found by the check", () => {
		const read = (text: string) => unfaded(text, readAppCode(text).code);
		assert.deepEqual(read("fn list() -> Div { div().max_h(px(9.)).overflow_y_scroll().child(rows) }"), ["list"]);
		assert.deepEqual(read("fn two() -> Div { let a = div().flex_shrink(1.).overflow_y_scroll(); let b = div().overflow_y_scroll(); under_panel_fades(a, &s).child(b) }"), ["two"]);
		assert.deepEqual(read("fn good() -> Div { let a = div().max_h(px(9.)).overflow_y_scroll(); under_panel_fades(a, &s) }"), []);
		assert.deepEqual(read("fn page() -> Div { div().size_full().overflow_y_scroll() }"), []);
	});
});
