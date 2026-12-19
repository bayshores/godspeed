/**
 * A key's glass is painted whole by `kit/glass.rs`: its fill lit from above and its lit rim. A key
 * glass's fill taken out of its glass (`glass.tile.fill`, `glass.lit.fill`, `glass.lesson.fill`,
 * `glass.danger.fill`, `tile_hover()`) and painted as a plain color loses both, so a key draws its
 * glass only through the painter (`glass::backdrop`, a `Key`), and a part that is no key takes its
 * own named glass (`glass.card` for a card's plate). The look itself (`look/`) makes these colors
 * and hands them to the Kit's theme. The uses left are listed in `exceptions/flat-key-glass.json`
 * by file, with `, N times` after it when the file holds N of them, so one more is a finding.
 */
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import path from "node:path";
import { describe, it } from "node:test";
import { appSources } from "./rust-source.ts";

const root = path.resolve(import.meta.dirname, "../..");
/** Where a key's glass is made and painted. */
const LOOK = "crates/app/src/look/";
const PAINTER = "crates/app/src/kit/glass.rs";
const FLAT_KEY_GLASS = /\.(?:tile|lit|lesson|danger)\.fill\b|\.tile_hover\(\)/g;

/** How many uses each listed file may hold. */
const LISTED: Record<string, number> = {};
for (const entry of Object.keys(JSON.parse(readFileSync(path.join(root, "tests/repo/exceptions/flat-key-glass.json"), "utf-8")) as Record<string, string>)) {
	const [, file, times] = /^(.*?)(?:, (\d+) times)?$/.exec(entry)!;
	LISTED[file!] = times ? Number(times) : 1;
}

/** The lines of `code` that take a key glass's fill out of its glass, once per use. */
function flatKeyGlassLines(code: string): number[] {
	return [...code.matchAll(FLAT_KEY_GLASS)].map((match: RegExpMatchArray) => code.slice(0, match.index).split("\n").length);
}

describe("a key's glass is painted whole", () => {
	it("finds a key glass's fill or the tile's hover tone taken out of the glass", () => {
		const sample = [
			"let bg = tokens.glass.tile.fill;",
			"let over = t.glass.tile_hover();",
			"glass::backdrop(tokens.glass.tile)",
			"let fill = tokens.glass.card.fill;",
			"Glass { fill, ..tokens.glass.tile }",
			"(t.glass.lit.fill, t.glass.lesson.fill, t.glass.danger.fill)",
			"self.glass.lit.tint = trace;",
		].join("\n");
		assert.deepEqual(flatKeyGlassLines(sample), [1, 2, 6, 6, 6]);
	});

	it("draws a key's glass only through the painter, apart from the listed uses", () => {
		const found: string[] = [];
		const seen = new Set<string>();
		for (const { file, code } of appSources()) {
			if (file === PAINTER || file.startsWith(LOOK)) continue;
			const lines = flatKeyGlassLines(code);
			if (lines.length === 0) continue;
			seen.add(file);
			const allowed = LISTED[file] ?? 0;
			if (lines.length > allowed) found.push(`${file}:${lines.join(",")}: ${lines.length} flat key glass fills, ${allowed} listed; draw the key through glass::backdrop or a Key`);
			if (lines.length < allowed) found.push(`${file}: ${lines.length} flat key glass fills, ${allowed} listed; lower its count in exceptions/flat-key-glass.json`);
		}
		const stale = Object.keys(LISTED).filter((file) => !seen.has(file));
		assert.deepEqual(found, [], found.join("\n"));
		assert.deepEqual(stale, [], "listed in exceptions/flat-key-glass.json but no longer there: remove them");
	});
});
