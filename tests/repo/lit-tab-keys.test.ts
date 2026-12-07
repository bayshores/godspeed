/**
 * Guards top-bar / lit-tab key styling and high-contrast token pairing across the gpui app:
 * - Every top-bar and lit-tab module (aligned with `top-bar-zoom.test.ts`) must use `KeyKind::Bar`,
 *   never `KeyKind::Flat`, `KeyKind::{..., Flat}` / `KeyKind::*` imports, or `keys::icon(...)`.
 * - Every lit-tab crumb and trigger function must call `.on_lit(...)` and must never call `.fill(...)`
 *   (which paints an opaque solid fill that breaks translucent lit-tab tones and the sliding marker).
 * - Never pair `tokens.text.one` or solid `tokens.status.*` backgrounds with `tokens.text.on_main`
 *   foreground (single-expression or via local `let` bindings), which breaks contrast on dark themes.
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

/** Every lit-tab crumb/trigger function that must style its key with `.on_lit(...)` and never `.fill(...)`. */
const REQUIRED_ON_LIT = new Map<string, readonly string[]>([
	["crates/app/src/look/quiet/lesson_head.rs", ["session_bar_crumb", "talk_more"]],
	["crates/app/src/kit/lesson/more.rs", ["lesson_more"]],
	["crates/app/src/look/quiet/top_bar/menus.rs", ["space_more_control"]],
	["crates/app/src/kit/cheat_sheet/head.rs", ["cheat_sheet_bar_crumb"]],
	["crates/app/src/look/quiet/mock.rs", ["mock_bar_crumb"]],
	["crates/app/src/look/quiet/top_bar/tabs.rs", ["top_tab", "space_tab_render"]],
]);

const SOLID_STATUS_FIELDS = new Set(["right", "soon", "wrong"]);

type TokenRole = "text_one" | "status" | "on_main";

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

/** Finds the byte offset of the first `.method(` call in `tokens`, or `-1`. */
function findMethodCall(tokens: readonly RustToken[], method: string): number {
	for (let i = 0; i + 2 < tokens.length; i += 1) {
		if (tokens[i]!.text === "." && tokens[i + 1]!.text === method && tokens[i + 2]!.text === "(") {
			return tokens[i]!.at;
		}
	}
	return -1;
}

/** Verifies each named function in `fnNames` exists, calls `.on_lit(`, and never calls `.fill(`. */
function litTabKeyProblems(text: string, fnNames: readonly string[], code = readAppCode(text).code): string[] {
	const fns = new Map(rustFunctions(rustTokens(text, code)).map((fn) => [fn.name, fn]));
	const issues: string[] = [];
	for (const name of fnNames) {
		const fn = fns.get(name);
		if (!fn) {
			issues.push(`${name}: function not found`);
			continue;
		}
		if (findMethodCall(fn.body, "on_lit") < 0) {
			issues.push(`${name} (line ${lineNumberAt(text, fn.body[0]?.at ?? 0)}): missing .on_lit(...) call`);
		}
		const fillAt = findMethodCall(fn.body, "fill");
		if (fillAt >= 0) {
			issues.push(`${name} (line ${lineNumberAt(text, fillAt)}): forbidden .fill(...) call on lit-tab key`);
		}
	}
	return issues;
}

/** Classifies a standalone member expression like `tokens.text.one` or `t.status.right`. */
function directTokenRole(expr: readonly RustToken[]): TokenRole | null {
	let start = 0;
	let end = expr.length;
	while (start < end && expr[start]!.text === "(" && expr[end - 1]!.text === ")") {
		start += 1;
		end -= 1;
	}
	// Reject compound/branching expressions so `if cond { a } else { b }` is never mis-bound.
	for (let i = start; i < end; i += 1) {
		const t = expr[i]!.text;
		if (t === "(" || t === ")" || t === "{" || t === "}" || t === "," || t === "if" || t === "match") {
			return null;
		}
	}
	for (let i = start; i + 3 < end; i += 1) {
		if (expr[i]!.text !== "." || expr[i + 2]!.text !== ".") continue;
		const group = expr[i + 1]!.text;
		const field = expr[i + 3]!.text;
		if (group === "text" && field === "one") return "text_one";
		if (group === "text" && field === "on_main") return "on_main";
		if (group === "status" && SOLID_STATUS_FIELDS.has(field)) return "status";
	}
	return null;
}

/** Splits a parenthesized comma-separated token slice at top-level commas. */
function splitTopLevelTuple(slice: readonly RustToken[]): RustToken[][] | null {
	if (slice.length < 2 || slice[0]!.text !== "(" || slice[slice.length - 1]!.text !== ")") {
		return null;
	}
	const parts: RustToken[][] = [];
	let cur: RustToken[] = [];
	let depth = 0;
	for (let i = 1; i < slice.length - 1; i += 1) {
		const tok = slice[i]!;
		if (tok.text === "(" || tok.text === "[" || tok.text === "{") depth += 1;
		else if (tok.text === ")" || tok.text === "]" || tok.text === "}") {
			depth -= 1;
			if (depth < 0) return null;
		} else if (tok.text === "," && depth === 0) {
			parts.push(cur);
			cur = [];
			continue;
		}
		cur.push(tok);
	}
	if (depth !== 0) return null;
	if (cur.length > 0) parts.push(cur);
	return parts;
}

/** Checks whether a `let` statement is a pure tuple destructuring `let (a, b) = (e0, e1)` and records bindings. */
function recordLetBindings(seg: readonly RustToken[], bindings: Map<string, TokenRole>): boolean {
	if (seg[0]?.text !== "let") return false;
	let eq = -1;
	let depth = 0;
	for (let i = 1; i < seg.length; i += 1) {
		const t = seg[i]!.text;
		if (t === "(" || t === "[" || t === "{") depth += 1;
		else if (t === ")" || t === "]" || t === "}") depth -= 1;
		else if (t === "=" && depth === 0 && seg[i + 1]?.text !== "=" && seg[i + 1]?.text !== ">") {
			eq = i;
			break;
		}
	}
	if (eq < 2 || eq + 1 >= seg.length) return false;
	const lhs = seg.slice(1, eq);
	const rhs = seg.slice(eq + 1);

	const lhsParts = splitTopLevelTuple(lhs);
	const rhsParts = splitTopLevelTuple(rhs);
	if (lhsParts && rhsParts && lhsParts.length === rhsParts.length) {
		for (let i = 0; i < lhsParts.length; i += 1) {
			const pat = lhsParts[i]!.filter((t) => t.text !== "mut");
			const name = pat.length === 1 && /^[A-Za-z_]\w*$/.test(pat[0]!.text) && pat[0]!.text !== "_" ? pat[0]!.text : null;
			if (!name) continue;
			const role = directTokenRole(rhsParts[i]!);
			if (role) bindings.set(name, role);
			else bindings.delete(name);
		}
		return true;
	}

	const simpleLhs = lhs.filter((t) => t.text !== "mut");
	const colon = simpleLhs.findIndex((t) => t.text === ":");
	const pat = colon >= 0 ? simpleLhs.slice(0, colon) : simpleLhs;
	if (pat.length === 1 && /^[A-Za-z_]\w*$/.test(pat[0]!.text) && pat[0]!.text !== "_") {
		const role = directTokenRole(rhs);
		if (role) bindings.set(pat[0]!.text, role);
		else bindings.delete(pat[0]!.text);
	}
	return false;
}

/** Finds expressions pairing `.text.one` or solid `.status.*` with `.text.on_main` (including via local `let` bindings). */
function badOnMainPairingLines(text: string, code = readAppCode(text).code): number[] {
	const tokens = rustTokens(text, code);
	const lines = new Set<number>();

	const checkFnBody = (body: readonly RustToken[]) => {
		const bindings = new Map<string, TokenRole>();
		const isMember = (slice: readonly RustToken[], at: number, a: string, b: string) =>
			slice[at]?.text === "." && slice[at + 1]?.text === a && slice[at + 2]?.text === "." && slice[at + 3]?.text === b;

		const checkSegment = (seg: readonly RustToken[]) => {
			if (seg.length === 0) return;
			if (recordLetBindings(seg, bindings)) return;
			let badBgAt = -1;
			let onMainAt = -1;
			let hasMainKey = false;
			for (let i = 0; i < seg.length; i += 1) {
				if (isMember(seg, i, "text", "one")) badBgAt = badBgAt < 0 ? seg[i]!.at : badBgAt;
				if (seg[i]?.text === "." && seg[i + 1]?.text === "status" && seg[i + 2]?.text === "." && SOLID_STATUS_FIELDS.has(seg[i + 3]?.text ?? "")) {
					badBgAt = badBgAt < 0 ? seg[i]!.at : badBgAt;
				}
				if (isMember(seg, i, "text", "on_main")) onMainAt = onMainAt < 0 ? seg[i]!.at : onMainAt;
				if (isMember(seg, i, "keys", "main")) hasMainKey = true;
				if (seg[i]?.text === "keys" && seg[i + 1]?.text === ":" && seg[i + 2]?.text === ":" && seg[i + 3]?.text === "main") {
					hasMainKey = true;
				}
				if (seg[i]?.text === "KeyKind" && seg[i + 1]?.text === ":" && seg[i + 2]?.text === ":" && seg[i + 3]?.text === "Main") {
					hasMainKey = true;
				}
				const prev = seg[i - 1]?.text ?? "";
				const next = seg[i + 1]?.text ?? "";
				if (prev !== "." && prev !== ":" && next !== ":" && next !== "(") {
					const bound = bindings.get(seg[i]!.text);
					if (bound === "text_one" || bound === "status") badBgAt = badBgAt < 0 ? seg[i]!.at : badBgAt;
					else if (bound === "on_main") onMainAt = onMainAt < 0 ? seg[i]!.at : onMainAt;
				}
			}
			if (badBgAt >= 0 && onMainAt >= 0 && !hasMainKey) {
				lines.add(lineNumberAt(text, Math.min(badBgAt, onMainAt)));
			}
		};

		let segStart = 0;
		for (let i = 0; i < body.length; i += 1) {
			const t = body[i]!.text;
			const isArrow = t === "=" && body[i + 1]?.text === ">";
			if (t === ";" || t === "{" || t === "}" || t === "else" || isArrow) {
				checkSegment(body.slice(segStart, i));
				segStart = isArrow ? i + 2 : i + 1;
				if (isArrow) i += 1;
			}
		}
		checkSegment(body.slice(segStart));
	};

	for (const fn of rustFunctions(tokens)) {
		checkFnBody(fn.body);
	}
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
	it("catches Flat/glob/icon violations, missing .on_lit() or forbidden .fill(), and bad on_main pairings", () => {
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
			"fn missing() { Key::new(id, KeyKind::Bar); }",
			"fn opaque() { Key::new(id, KeyKind::Bar).fill(bg).on_lit(ink, bg); }",
		].join("\n");
		assert.deepEqual(litTabKeyProblems(onLitSample, ["good", "missing", "opaque"]), [
			"missing (line 2): missing .on_lit(...) call",
			"opaque (line 3): forbidden .fill(...) call on lit-tab key",
		]);

		const pairSample = [
			"fn bad_tuple() { let _ = (tokens.text.one, tokens.text.on_main); }",
			"fn bad_check() { let _ = (tokens.text.one, Some(Icon::new(Check).text_color(tokens.text.on_main))); }",
			"fn bad_status_tuple() { let _ = (tokens.status.right, tokens.text.on_main); }",
			"fn bad_status_soon() { let bg = tokens.status.soon; let fg = tokens.text.on_main; let _ = div().bg(bg).child(Words::new(\"Part\", Role::Small, fg)); }",
			"fn bad_let_text_one() { let bg = tokens.text.one; let fg = tokens.text.on_main; let _ = div().bg(bg).child(Words::new(\"1\", Role::Small, fg)); }",
			"fn bad_let_status() { let bg = tokens.status.wrong; let fg = tokens.text.on_main; let _ = div().bg(bg).child(Words::new(\"No\", Role::Small, fg)); }",
			"fn bad_destructure_paired() { let (bg, fg) = (tokens.text.one, tokens.text.on_main); let _ = div().bg(bg).text_color(fg); }",
			"fn ok_destructure_unrelated() { let (a, b) = (t.text.one, t.text.on_main); let _ = Words::new(\"Hi\", Role::Body, a); let _ = Key::new(id, KeyKind::Main).child(Words::new(\"Go\", Role::MainKey, b)); }",
			"fn ok_branch(picked: bool) { let fg = if picked { tokens.text.on_main } else { tokens.text.one }; }",
			"fn ok_match(m: M) { let _ = match m { M::A => tokens.text.one, M::B => tokens.text.on_main }; }",
			"fn ok_fixed() { let _ = (tokens.text.one, tokens.surface.page); let _ = (tokens.status.right, tokens.on_status()); }",
		].join("\n");
		assert.deepEqual(badOnMainPairingLines(pairSample), [1, 2, 3, 4, 5, 6, 7]);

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

	it("requires every lit-tab crumb and trigger function to call .on_lit(...) and never .fill(...)", () => {
		const sources = new Map(appSources().map((s) => [s.file, s]));
		const hits: string[] = [];
		for (const [file, fnNames] of REQUIRED_ON_LIT) {
			const src = sources.get(file);
			assert.ok(src, `expected lit-tab file missing: ${file}`);
			for (const issue of litTabKeyProblems(src.text, fnNames, src.code)) {
				hits.push(`${file}: ${issue}`);
			}
		}
		assert.deepEqual(hits, [], hits.join("\n"));
	});

	it("forbids pairing tokens.text.one or solid tokens.status.* with tokens.text.on_main across crates/app", () => {
		const hits: string[] = [];
		for (const { file, text, code } of appSources()) {
			for (const line of badOnMainPairingLines(text, code)) {
				hits.push(`${file}:${line}: do not pair tokens.text.one or solid tokens.status.* with tokens.text.on_main; use tokens.surface.page or tokens.on_status()`);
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
