/**
 * Top-bar and lit-tab controls must use `KeyKind::Bar` (with `.on_lit(...)` over lit space/Home
 * tabs), never `KeyKind::Flat`, which hovers in opaque dark `tokens.keys.flat.hover`, opens menus
 * in opaque `tokens.surface.selected`, and falls back to raw un-clamped tooltips. Also verifies
 * `layout_check::hover_contrast` stays wired into `crates/app/src/layout_check/mod.rs`.
 */
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import path from "node:path";
import { describe, it } from "node:test";
import { appSources, readAppCode, rustTokens } from "./rust-source.ts";

const TOP_BAR_DIR = "crates/app/src/look/quiet/top_bar/";
const TOP_BAR_EXACT = new Set([
	"crates/app/src/look/quiet/top_bar.rs",
	"crates/app/src/look/quiet/lesson_head.rs",
	"crates/app/src/kit/lesson/more.rs",
	"crates/app/src/kit/cheat_sheet/head.rs",
	"crates/app/src/look/quiet/mock.rs",
]);

function isTopBarModule(file: string): boolean {
	return file.startsWith(TOP_BAR_DIR) || TOP_BAR_EXACT.has(file);
}

function lineNumberAt(text: string, offset: number): number {
	return text.slice(0, offset).split("\n").length;
}

/** Finds every `KeyKind::Flat` reference in `text` (ignoring comments, strings, and test blocks). */
function flatKeyKindLines(text: string, code = readAppCode(text).code): number[] {
	const tokens = rustTokens(text, code);
	const lines: number[] = [];
	for (let i = 0; i + 3 < tokens.length; i += 1) {
		if (tokens[i]!.text === "KeyKind" && tokens[i + 1]!.text === ":" && tokens[i + 2]!.text === ":" && tokens[i + 3]!.text === "Flat") {
			lines.push(lineNumberAt(text, tokens[i]!.at));
		}
	}
	return lines;
}

/** Whether `text` declares `mod hover_contrast;` in live code (not commented out). */
function hasHoverContrastMod(text: string): boolean {
	const tokens = rustTokens(text);
	for (let i = 0; i + 2 < tokens.length; i += 1) {
		if (tokens[i]!.text === "mod" && tokens[i + 1]!.text === "hover_contrast" && tokens[i + 2]!.text === ";") {
			return true;
		}
	}
	return false;
}

describe("lit-tab top-bar keys", () => {
	it("catches KeyKind::Flat (bare or qualified) while allowing KeyKind::Bar, comments and strings", () => {
		const sample = [
			'fn bad_bare() { let _ = Key::new(ctl("head", "title"), KeyKind::Flat); }',
			'fn bad_qual() { let _ = keys::Key::new(ctl("head", "more"), keys::KeyKind::Flat); }',
			'fn ok_bar() { let _ = Key::new(ctl("head", "title"), KeyKind::Bar).on_lit(ink); }',
			'fn ok_text() { let _ = "KeyKind::Flat"; /* KeyKind::Flat */ }',
		].join("\n");
		assert.deepEqual(flatKeyKindLines(sample), [1, 2]);
		assert.equal(hasHoverContrastMod("mod home_keys;\nmod hover_contrast;\nmod rules;"), true);
		assert.equal(hasHoverContrastMod("// mod hover_contrast;\nmod rules;"), false);
	});

	it("forbids KeyKind::Flat in every top-bar and lit-tab crumb module", () => {
		const checked: string[] = [];
		const hits: string[] = [];
		for (const { file, text, code } of appSources()) {
			if (!isTopBarModule(file)) continue;
			checked.push(file);
			for (const line of flatKeyKindLines(text, code)) {
				hits.push(`${file}:${line}: KeyKind::Flat is forbidden in top-bar/lit-tab modules; use KeyKind::Bar (with .on_lit(...) on lit tabs)`);
			}
		}
		for (const expected of TOP_BAR_EXACT) {
			assert.ok(checked.includes(expected), `expected top-bar module missing: ${expected}`);
		}
		assert.ok(checked.some((file) => file.startsWith(TOP_BAR_DIR)), `no files found under ${TOP_BAR_DIR}`);
		assert.deepEqual(hits, [], hits.join("\n"));
	});

	it("keeps layout_check::hover_contrast wired in crates/app/src/layout_check/mod.rs", () => {
		const modPath = path.resolve(import.meta.dirname, "../../crates/app/src/layout_check/mod.rs");
		const text = readFileSync(modPath, "utf-8");
		assert.equal(hasHoverContrastMod(text), true, "crates/app/src/layout_check/mod.rs must declare `mod hover_contrast;`");
	});
});
