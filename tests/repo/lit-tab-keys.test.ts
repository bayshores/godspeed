/**
 * Guards top-bar / lit-tab key styling and high-contrast token pairing across the gpui app:
 * - Every top-bar and lit-tab module (aligned with `top-bar-zoom.test.ts`) must use `KeyKind::Bar`,
 *   never `KeyKind::Flat`, `KeyKind::{..., Flat}` / `KeyKind::*` imports, or `keys::icon(...)`.
 * - Every lit-tab crumb and trigger function must call `.on_lit(...)` for translucent contrast-safe
 *   hover/open highlights.
 * - Never pair `tokens.text.one` background with `tokens.text.on_main` foreground in a single
 *   tuple/builder expression (which yields 1.00:1 invisible ink on Dark Graphite and Night).
 * - `layout_check::hover_contrast` stays wired into `crates/app/src/layout_check/mod.rs`.
 */
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import path from "node:path";
import { describe, it } from "node:test";
import { appSources, readAppCode, rustFunctions, type RustToken, rustTokens } from "./rust-source.ts";

const TOP_BAR_DIR = "crates/app/src/look/quiet/top_bar/";
const TOP_BAR_EXACT = new Set([
	"crates/app/src/look/quiet/top_bar.rs",
	"crates/app/src/look/quiet/lesson_head.rs",
	"crates/app/src/kit/lesson/more.rs",
	"crates/app/src/kit/cheat_sheet/head.rs",
	"crates/app/src/look/quiet/mock.rs",
	"crates/app/src/look/quiet/menu_row.rs",
	"crates/app/src/look/quiet/strip.rs",
	"crates/app/src/look/quiet/bar_find.rs",
]);

/** Every lit-tab crumb/trigger function that must style its key with `.on_lit(...)`. */
const REQUIRED_ON_LIT = new Map<string, readonly string[]>([
	["crates/app/src/look/quiet/lesson_head.rs", ["session_bar_crumb", "talk_more"]],
	["crates/app/src/kit/lesson/more.rs", ["lesson_more"]],
	["crates/app/src/look/quiet/top_bar/menus.rs", ["space_more_control"]],
	["crates/app/src/kit/cheat_sheet/head.rs", ["cheat_sheet_bar_crumb"]],
	["crates/app/src/look/quiet/mock.rs", ["mock_bar_crumb"]],
	["crates/app/src/look/quiet/top_bar/tabs.rs", ["top_tab", "space_tab_render"]],
]);

function isTopBarModule(file: string): boolean {
	return file.startsWith(TOP_BAR_DIR) || TOP_BAR_EXACT.has(file);
}

function lineNumberAt(text: string, offset: number): number {
	return text.slice(0, offset).split("\n").length;
}

/** Finds forbidden `KeyKind::Flat`, `KeyKind::{..., Flat}` / `KeyKind::*`, and `icon(...)` uses. */
function forbiddenTopBarKeyLines(text: string, code = readAppCode(text).code): string[] {
	const tokens = rustTokens(text, code);
	const hits: string[] = [];
	for (let i = 0; i < tokens.length; i += 1) {
		const cur = tokens[i]!;
		if (cur.text === "KeyKind" && tokens[i + 1]?.text === ":" && tokens[i + 2]?.text === ":") {
			const next = tokens[i + 3];
			if (next?.text === "Flat" || next?.text === "*") {
				hits.push(`line ${lineNumberAt(text, cur.at)}: KeyKind::${next.text}`);
			} else if (next?.text === "{") {
				let depth = 1;
				for (let j = i + 4; j < tokens.length && depth > 0; j += 1) {
					const t = tokens[j]!.text;
					if (t === "{") depth += 1;
					else if (t === "}") depth -= 1;
					else if (t === "Flat" || t === "*") {
						hits.push(`line ${lineNumberAt(text, tokens[j]!.at)}: KeyKind::{..., ${t}}`);
					}
				}
			}
		} else if (cur.text === "keys" && tokens[i + 1]?.text === ":" && tokens[i + 2]?.text === ":" && tokens[i + 3]?.text === "icon" && tokens[i + 4]?.text === "(") {
			hits.push(`line ${lineNumberAt(text, cur.at)}: keys::icon(...)`);
		} else if (cur.text === "icon" && tokens[i + 1]?.text === "(" && !["fn", ".", ":"].includes(tokens[i - 1]?.text ?? "")) {
			hits.push(`line ${lineNumberAt(text, cur.at)}: icon(...)`);
		}
	}
	return hits;
}

/** Checks whether a token slice contains a `.on_lit(` method call. */
function callsOnLit(tokens: readonly RustToken[]): boolean {
	for (let i = 0; i + 2 < tokens.length; i += 1) {
		if (tokens[i]!.text === "." && tokens[i + 1]!.text === "on_lit" && tokens[i + 2]!.text === "(") {
			return true;
		}
	}
	return false;
}

/** Verifies each named function in `fnNames` exists in `text` and calls `.on_lit(`. */
function missingOnLitFunctions(text: string, fnNames: readonly string[], code = readAppCode(text).code): string[] {
	const fns = new Map(rustFunctions(rustTokens(text, code)).map((fn) => [fn.name, fn]));
	const missing: string[] = [];
	for (const name of fnNames) {
		const fn = fns.get(name);
		if (!fn) {
			missing.push(`${name}: function not found`);
			continue;
		}
		if (!callsOnLit(fn.body)) {
			missing.push(`${name} (line ${lineNumberAt(text, fn.body[0]?.at ?? 0)}): missing .on_lit(...) call`);
		}
	}
	return missing;
}

/** Finds tuples or branch-free expressions pairing `.text.one` with `.text.on_main`. */
function textOneWithOnMainLines(text: string, code = readAppCode(text).code): number[] {
	const tokens = rustTokens(text, code);
	const lines = new Set<number>();
	const isMember = (at: number, a: string, b: string) =>
		tokens[at]?.text === "." && tokens[at + 1]?.text === a && tokens[at + 2]?.text === "." && tokens[at + 3]?.text === b;

	// Split into branch-free segments (stopping at `;`, `{`, `}`, `else`, `=>`) so match/if arms
	// never cross-contaminate, while tuples like `(tokens.text.one, Some(...text_color(tokens.text.on_main)))`
	// and builder chains `.bg(tokens.text.one)...text_color(tokens.text.on_main)` stay in one segment.
	let segStart = 0;
	const checkSegment = (start: number, end: number) => {
		let textOneAt = -1;
		let onMainAt = -1;
		let hasMainKey = false;
		for (let i = start; i < end; i += 1) {
			if (isMember(i, "text", "one")) textOneAt = tokens[i]!.at;
			if (isMember(i, "text", "on_main")) onMainAt = tokens[i]!.at;
			if (isMember(i, "keys", "main")) hasMainKey = true;
			if (tokens[i]?.text === "KeyKind" && tokens[i + 1]?.text === ":" && tokens[i + 2]?.text === ":" && tokens[i + 3]?.text === "Main") {
				hasMainKey = true;
			}
		}
		if (textOneAt >= 0 && onMainAt >= 0 && !hasMainKey) {
			lines.add(lineNumberAt(text, Math.min(textOneAt, onMainAt)));
		}
	};

	for (let i = 0; i < tokens.length; i += 1) {
		const t = tokens[i]!.text;
		const isArrow = t === "=" && tokens[i + 1]?.text === ">";
		if (t === ";" || t === "{" || t === "}" || t === "else" || isArrow) {
			checkSegment(segStart, i);
			segStart = isArrow ? i + 2 : i + 1;
			if (isArrow) i += 1;
		}
	}
	checkSegment(segStart, tokens.length);
	return [...lines].sort((a, b) => a - b);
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

describe("lit-tab top-bar keys and contrast pairings", () => {
	it("catches Flat/glob/icon top-bar violations, missing .on_lit(), and text.one+on_main pairs", () => {
		const badBar = [
			"use crate::kit::keys::KeyKind::{Bar, Flat};",
			"use crate::kit::keys::KeyKind::*;",
			'fn a() { let _ = Key::new(ctl("head", "title"), KeyKind::Flat); }',
			'fn b() { let _ = keys::icon("head", "x", glyph, cx); }',
			'fn c() { let _ = icon("head", "x", glyph, cx); }',
			'fn ok() { let _ = Key::new(ctl("head", "title"), KeyKind::Bar).on_lit(ink, bg); let _ = x.icon(); let _ = "KeyKind::Flat"; }',
		].join("\n");
		assert.deepEqual(forbiddenTopBarKeyLines(badBar), [
			"line 1: KeyKind::{..., Flat}",
			"line 2: KeyKind::*",
			"line 3: KeyKind::Flat",
			"line 4: keys::icon(...)",
			"line 5: icon(...)",
		]);

		const onLitSample = [
			"fn good() { Key::new(id, KeyKind::Bar).on_lit(ink, bg); }",
			"fn bad() { Key::new(id, KeyKind::Bar); }",
		].join("\n");
		assert.deepEqual(missingOnLitFunctions(onLitSample, ["good", "bad"]), ["bad (line 2): missing .on_lit(...) call"]);

		const pairSample = [
			"fn bad_tuple() { let _ = (tokens.text.one, tokens.text.on_main); }",
			"fn bad_check() { let _ = (tokens.text.one, Some(Icon::new(Check).text_color(tokens.text.on_main))); }",
			"fn ok_branch(picked: bool) { let fg = if picked { tokens.text.on_main } else { tokens.text.one }; }",
			"fn ok_match(m: M) { let _ = match m { M::A => tokens.text.one, M::B => tokens.text.on_main }; }",
			"fn ok_fixed() { let _ = (tokens.text.one, tokens.surface.page); }",
		].join("\n");
		assert.deepEqual(textOneWithOnMainLines(pairSample), [1, 2]);

		assert.equal(hasHoverContrastMod("mod home_keys;\nmod hover_contrast;\nmod rules;"), true);
		assert.equal(hasHoverContrastMod("// mod hover_contrast;\nmod rules;"), false);
	});

	it("forbids KeyKind::Flat, glob/Flat imports, and keys::icon() in every top-bar module", () => {
		const checked: string[] = [];
		const hits: string[] = [];
		for (const { file, text, code } of appSources()) {
			if (!isTopBarModule(file)) continue;
			checked.push(file);
			for (const hit of forbiddenTopBarKeyLines(text, code)) {
				hits.push(`${file}: ${hit} is forbidden in top-bar/lit-tab modules; use KeyKind::Bar (with .on_lit(ink, bg) on lit tabs)`);
			}
		}
		for (const expected of TOP_BAR_EXACT) {
			assert.ok(checked.includes(expected), `expected top-bar module missing: ${expected}`);
		}
		assert.ok(checked.some((file) => file.startsWith(TOP_BAR_DIR)), `no files found under ${TOP_BAR_DIR}`);
		assert.deepEqual(hits, [], hits.join("\n"));
	});

	it("requires every lit-tab crumb and trigger function to call .on_lit(...)", () => {
		const sources = new Map(appSources().map((s) => [s.file, s]));
		const hits: string[] = [];
		for (const [file, fnNames] of REQUIRED_ON_LIT) {
			const src = sources.get(file);
			assert.ok(src, `expected lit-tab file missing: ${file}`);
			for (const issue of missingOnLitFunctions(src.text, fnNames, src.code)) {
				hits.push(`${file}: ${issue}`);
			}
		}
		assert.deepEqual(hits, [], hits.join("\n"));
	});

	it("forbids pairing tokens.text.one with tokens.text.on_main across crates/app", () => {
		const hits: string[] = [];
		for (const { file, text, code } of appSources()) {
			for (const line of textOneWithOnMainLines(text, code)) {
				hits.push(`${file}:${line}: do not pair tokens.text.one with tokens.text.on_main (invisible 1.00:1 on Dark Graphite/Night); use tokens.surface.page`);
			}
		}
		assert.deepEqual(hits, [], hits.join("\n"));
	});

	it("keeps layout_check::hover_contrast wired in crates/app/src/layout_check/mod.rs", () => {
		const modPath = path.resolve(import.meta.dirname, "../../crates/app/src/layout_check/mod.rs");
		const text = readFileSync(modPath, "utf-8");
		assert.equal(hasHoverContrastMod(text), true, "crates/app/src/layout_check/mod.rs must declare `mod hover_contrast;`");
	});
});
