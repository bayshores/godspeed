/**
 * A key's corner in the gpui app comes from the look's `radius` rungs, never a number written at the
 * key, as a figure or as a named constant: `.corner(px(15.))` or `.corner(px(SHEET_STEP))` drifts
 * from the next key's corner, while `.corner(tokens.radius.row)` stays one with every row. A corner
 * of 0 (a square edge) is allowed.
 */
import assert from "node:assert/strict";
import { describe, it } from "node:test";
import { appSources } from "./rust-source.ts";

/** `.corner(px(<number>))` with a number other than 0, or `.corner(px(<CONSTANT>))`. */
const LITERAL_CORNER = /\.corner\(\s*px\(\s*(\d+(?:\.\d*)?|[A-Z][A-Z0-9_]*)\s*\)\s*\)/g;

function literalCorners(code: string): number[] {
	const lines: number[] = [];
	for (const match of code.matchAll(LITERAL_CORNER)) {
		if (Number(match[1]) !== 0) lines.push(code.slice(0, match.index).split("\n").length);
	}
	return lines;
}

describe("key corners", () => {
	it("finds a corner written as a number", () => {
		assert.deepEqual(literalCorners("Key::new(id, kind)\n\t.corner(px(15.))\n\t.corner(px(0.))\n\t.corner(px(SHEET_STEP))"), [2, 4]);
		assert.deepEqual(literalCorners("key.corner(tokens.radius.row)"), []);
	});

	it("takes every corner in the app from the look's radius rungs", () => {
		const found = appSources().flatMap(({ file, code }) => literalCorners(code).map((line) => `${file}:${line}`));
		assert.deepEqual(found, [], "use a `tokens.radius` rung, or add one to `Radii` in look/tokens.rs");
	});
});
