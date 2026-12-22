/**
 * Every scroll the gpui app makes by itself goes through crates/app/src/motion/scroll.rs, which
 * glides the view on the Zen spring, or puts it at its place at once when its content is replaced.
 * A direct call of one of gpui's methods that move a view (`SCROLLS`) anywhere else in the code the
 * app builds would make the view jump: a method call (`.set_offset(`), a call by its path
 * (`ScrollHandle::set_offset(&handle, ...)`) or the method taken as a value. gpui-base's
 * `reveal_range` is left out: the app's text views never scroll themselves, so it only asks where a
 * place is laid out, and Find's glide moves the column. A place that waits on another change is
 * named by file and call in tests/repo/exceptions/scroll-glides.json with its reason; a name no
 * longer found there fails.
 */
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import path from "node:path";
import { describe, it } from "node:test";
import { appSources, rustTokens } from "./rust-source.ts";

const root = path.resolve(import.meta.dirname, "../..");
const OWNER = "crates/app/src/motion/scroll.rs";
const LIST = "tests/repo/exceptions/scroll-glides.json";
/** gpui's methods that move a view: `ScrollHandle`'s, `ListState`'s, `UniformListScrollHandle`'s,
 * `ScrollAnchor`'s, and the list and editor views' of GPUI Kit. */
const SCROLLS = new Set([
	"set_offset",
	"scroll_to_bottom",
	"scroll_to_top_of_item",
	"hold_item",
	"scroll_to_item",
	"scroll_to_item_strict",
	"scroll_to_item_with_offset",
	"scroll_to_item_strict_with_offset",
	"scroll_to",
	"scroll_to_end",
	"scroll_to_reveal_item",
	"scroll_by",
	"scroll_by_y_f64",
	"set_offset_from_scrollbar",
	"reveal_item",
]);

/** Each direct scroll call in `text` (as `code` leaves it), as `.name(` or `::name`, once per name:
 * a method called on a value, or one named by its path, called or taken as a value. */
function scrollCalls(text: string, code?: string): string[] {
	const tokens = rustTokens(text, code).map((token) => token.text);
	const found = new Set<string>();
	tokens.forEach((token, i) => {
		const name = tokens[i + 1] ?? "";
		if (!SCROLLS.has(name)) return;
		if (token === "." && tokens[i + 2] === "(") found.add(`.${name}(`);
		if (token === ":" && tokens[i - 1] === ":") found.add(`::${name}`);
	});
	return [...found];
}

describe("scrolls the app makes by itself", () => {
	const allowed = JSON.parse(readFileSync(path.join(root, LIST), "utf-8")) as Record<string, string>;
	const calls = appSources()
		.filter(({ file }) => file.startsWith("crates/app/") && file !== OWNER)
		.flatMap(({ file, text, code }) => scrollCalls(text, code).map((call) => `${file}: ${call}`));

	it("finds each direct scroll call, and not one in a comment, a string, a field or another method", () => {
		const made = [
			"handle.set_offset(point(px(0.), px(0.)));",
			"self.column.scroll_to_bottom();",
			"list.scroll_to_item(3);",
			"page.column.scroll_to_top_of_item(at);",
			"handle.set_offset(point(px(0.), px(9.)));",
			"state.scroll_to(ListOffset { item_ix: 0, offset_in_item: px(0.) });",
			"state.scroll_by(px(40.));",
			"state.scroll_to_end();",
			"state.scroll_to_reveal_item(2);",
			"uniform.scroll_to_item_strict(4, ScrollStrategy::Top);",
			"uniform.scroll_to_item_with_offset(4, ScrollStrategy::Top, 1);",
			"uniform.scroll_to_item_strict_with_offset(4, ScrollStrategy::Top, 1);",
			"anchor.scroll_to(window, cx);",
			"state.set_offset_from_scrollbar(point(px(0.), px(3.)));",
			"editor.scroll_by_y_f64(12., cx);",
			"list.reveal_item(2, window, cx);",
			"handle.hold_item(3, was);",
			"self.column\n\t.scroll_to_bottom /* now */ ();",
			"// handle.scroll_to_item(1);",
			'let words = "scroll.set_offset(";',
			"fn set_offset(&self) {}",
			"let at = handle.offset();",
			"self.reveal.scroll_to.set(None);",
		].join("\n");
		assert.deepEqual(scrollCalls(made), [
			".set_offset(",
			".scroll_to_bottom(",
			".scroll_to_item(",
			".scroll_to_top_of_item(",
			".scroll_to(",
			".scroll_by(",
			".scroll_to_end(",
			".scroll_to_reveal_item(",
			".scroll_to_item_strict(",
			".scroll_to_item_with_offset(",
			".scroll_to_item_strict_with_offset(",
			".set_offset_from_scrollbar(",
			".scroll_by_y_f64(",
			".reveal_item(",
			".hold_item(",
		]);
	});

	it("finds a scroll called by its path or taken as a value", () => {
		const made = [
			"ScrollHandle::set_offset(&handle, point(px(0.), px(0.)));",
			"<ScrollHandle>::scroll_to_bottom(&handle);",
			"let jump = gpui::ScrollHandle::scroll_to_item;",
			"ids.iter().for_each(|_| ScrollAnchor::scroll_to(&anchor, window, cx));",
			"handles.iter().for_each(ListState::scroll_to_end);",
			"use crate::motion::scroll::place;",
		].join("\n");
		assert.deepEqual(scrollCalls(made), ["::set_offset", "::scroll_to_bottom", "::scroll_to_item", "::scroll_to", "::scroll_to_end"]);
	});

	it(`go only through ${OWNER}`, () => {
		const found = calls.filter((name) => !(name in allowed));
		assert.deepEqual(found, [], `A scroll the app makes by itself glides through motion::scroll::Glide, or is put in place at once by motion::scroll::place for content that is replaced:\n${found.join("\n")}`);
	});

	it("are listed only where such a call is still written", () => {
		const names = new Set(calls);
		const stale = Object.keys(allowed).filter((name) => !names.has(name));
		assert.deepEqual(stale, [], `These listed calls are gone: take them off ${LIST}:\n${stale.join("\n")}`);
	});
});
