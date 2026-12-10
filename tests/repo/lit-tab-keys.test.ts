/**
 * Guards the top bar's tiles and its one lit thing, and high-contrast token pairing across the gpui app:
 * - A top-bar module (aligned with `top-bar-zoom.test.ts`) never uses `KeyKind::Row`, `KeyKind::Tile`,
 *   `KeyKind::Quiet`, `KeyKind::{..., Row}` / `KeyKind::*` imports, or `keys::icon(...)`: its tiles
 *   come from `kit/bar_tile.rs`, the one place that builds a `KeyKind::BarTile`.
 * - The lit glass (`glass.lit`) is drawn in the bar only by `top_bar/lit.rs`.
 * - No top-bar module gives a key its own `.fill(...)` or picks it with `.selected(...)`, and a
 *   `KeyKind::Bar` key in a bar function that opens a menu shows `.pressed_while_open()`: a menu's
 *   host picks its key while open, which would light it. So the open tab stays the bar's one lit
 *   thing. The menu row above the bar (Windows and Linux) keeps its own filled open look.
 * - Never pair `tokens.text.one` or solid `tokens.status.*` backgrounds with `tokens.text.on_main`
 *   foreground (single-expression or via local `let` bindings), which breaks contrast on dark themes.
 * - `layout_check::hover_contrast` stays wired into `crates/app/src/layout_check/mod.rs`.
 */
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import path from "node:path";
import { describe, it } from "node:test";
import { appSources, readAppCode, rustFunctions, type RustToken, rustTokens, TOP_BAR_DIR, TOP_BAR_FILES, TOP_BAR_MIXED_FUNCTIONS } from "./rust-source.ts";

const TOP_BAR_EXACT = new Set<string>([
	...TOP_BAR_FILES,
	...TOP_BAR_MIXED_FUNCTIONS.keys(),
]);

/** The one file that builds a bar tile, besides the key's own files that name its kind. */
const BAR_TILE_HOME = "crates/app/src/kit/bar_tile.rs";
const KEY_KIND_FILES = new Set(["crates/app/src/kit/keys.rs", "crates/app/src/kit/key_ranks.rs"]);
/** The one top-bar file that draws the lit glass. */
const LIT_HOME = "crates/app/src/look/quiet/top_bar/lit.rs";
/** The menu row above the bar (Windows and Linux) keeps its own flat words, its open menu filled. */
const MENU_ROW = "crates/app/src/look/quiet/menu_row.rs";

const SOLID_STATUS_FIELDS = new Set(["right", "soon", "wrong"]);

type TokenRole = "text_one" | "status" | "on_main";

function isTopBarModule(file: string): boolean {
	return file.startsWith(TOP_BAR_DIR) || TOP_BAR_EXACT.has(file);
}

/** The code of `file` that draws in the top bar: in a mixed file, only its named bar functions. */
function barCode(file: string, text: string, code: string): string {
	const names = TOP_BAR_MIXED_FUNCTIONS.get(file);
	if (!names) return code;
	const kept = rustFunctions(rustTokens(text, code))
		.filter((fn) => names.includes(fn.name))
		.map((fn) => [fn.body[0]!.at, fn.body[fn.body.length - 1]!.at + 1] as const);
	return [...code].map((ch, at) => (ch === "\n" || kept.some(([from, to]) => at >= from && at < to) ? ch : " ")).join("");
}

function lineNumberAt(text: string, offset: number): number {
	return text.slice(0, offset).split("\n").length;
}

const FORBIDDEN_KINDS = new Set(["Row", "Tile", "Quiet", "*"]);

/** Finds forbidden `KeyKind::Row`, `::Tile`, `::Quiet`, `KeyKind::{..., Row}` / `KeyKind::*`, and `icon(...)` uses. */
function forbiddenTopBarKeyLines(text: string, code = readAppCode(text).code): string[] {
	const tokens = rustTokens(text, code);
	const hits: string[] = [];
	for (let i = 0; i < tokens.length; i += 1) {
		const cur = tokens[i]!;
		if (cur.text === "KeyKind" && tokens[i + 1]?.text === ":" && tokens[i + 2]?.text === ":") {
			const next = tokens[i + 3];
			if (next && FORBIDDEN_KINDS.has(next.text)) {
				hits.push(`line ${lineNumberAt(text, cur.at)}: KeyKind::${next.text}`);
			} else if (next?.text === "{") {
				let depth = 1;
				for (let j = i + 4; j < tokens.length && depth > 0; j += 1) {
					const t = tokens[j]!.text;
					if (t === "{") depth += 1;
					else if (t === "}") depth -= 1;
					else if (FORBIDDEN_KINDS.has(t)) {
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

/** Each `KeyKind::BarTile` named in `text`. */
function barTileLines(text: string, code = readAppCode(text).code): number[] {
	const tokens = rustTokens(text, code);
	const lines: number[] = [];
	for (let i = 0; i + 3 < tokens.length; i += 1) {
		if (tokens[i]!.text === "KeyKind" && tokens[i + 1]!.text === ":" && tokens[i + 2]!.text === ":" && tokens[i + 3]!.text === "BarTile") {
			lines.push(lineNumberAt(text, tokens[i]!.at));
		}
	}
	return lines;
}

/** Each `glass.lit` read in `text`: the lit glass. */
function litGlassLines(text: string, code = readAppCode(text).code): number[] {
	const tokens = rustTokens(text, code);
	const lines: number[] = [];
	for (let i = 0; i + 2 < tokens.length; i += 1) {
		if (tokens[i]!.text === "glass" && tokens[i + 1]!.text === "." && tokens[i + 2]!.text === "lit") {
			lines.push(lineNumberAt(text, tokens[i]!.at));
		}
	}
	return lines;
}

/** Each `.fill(...)` and `.selected(...)` in `text`: either would light a key. */
function secondLitLines(text: string, code = readAppCode(text).code): string[] {
	const tokens = rustTokens(text, code);
	const hits: string[] = [];
	for (let i = 0; i + 2 < tokens.length; i += 1) {
		if (tokens[i]!.text !== "." || tokens[i + 2]!.text !== "(") continue;
		const method = tokens[i + 1]!.text;
		if (method === "fill" || method === "selected") hits.push(`line ${lineNumberAt(text, tokens[i]!.at)}: .${method}(...)`);
	}
	return hits;
}

/** Whether `tokens[i..]` starts `a::b`. */
function isPath(tokens: readonly RustToken[], i: number, a: string, b: string): boolean {
	return tokens[i]?.text === a && tokens[i + 1]?.text === ":" && tokens[i + 2]?.text === ":" && tokens[i + 3]?.text === b;
}

/**
 * Each `KeyKind::Bar` key built in a function that opens a menu (`menu::hanging`, `menu::menu`,
 * `popup::host`) whose builder chain lacks `.pressed_while_open()`: its menu's host would pick it
 * while open, which lights it.
 */
function litOpenKeyLines(text: string, code = readAppCode(text).code): number[] {
	const lines: number[] = [];
	for (const fn of rustFunctions(rustTokens(text, code))) {
		const body = fn.body;
		const opensMenu = body.some((_, i) => isPath(body, i, "menu", "hanging") || isPath(body, i, "menu", "menu") || isPath(body, i, "popup", "host"));
		if (!opensMenu) continue;
		for (let i = 0; i < body.length; i += 1) {
			if (!isPath(body, i, "KeyKind", "Bar")) continue;
			// The chain runs from inside `Key::new(` to the end of its statement or argument.
			let depth = 1;
			let pressed = false;
			for (let at = i + 4; at < body.length; at += 1) {
				const mark = body[at]!.text;
				if (mark === "(") depth += 1;
				else if (mark === ")") depth -= 1;
				else if (mark === "pressed_while_open") pressed = true;
				else if (depth === 0 && (mark === ";" || mark === "," || mark === "}")) break;
				if (depth < 0) break;
			}
			if (!pressed) lines.push(lineNumberAt(text, body[i]!.at));
		}
	}
	return lines;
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

/** Returns the consistent `TokenRole` referenced in a color `expr` (including bound locals), or `null` if mixed, non-color widget, or none. */
function exprTokenRole(expr: readonly RustToken[], bindings: ReadonlyMap<string, TokenRole>): TokenRole | null {
	for (let i = 0; i < expr.length; i += 1) {
		const t = expr[i]!.text;
		if (t === "." && (expr[i + 1]?.text === "child" || expr[i + 1]?.text === "children") && expr[i + 2]?.text === "(") {
			return null;
		}
		if ((t === "Key" || t === "Words" || t === "Icon") && expr[i + 1]?.text === ":" && expr[i + 2]?.text === ":" && expr[i + 3]?.text === "new") {
			return null;
		}
	}
	let hasTextOne = false;
	let hasStatus = false;
	let hasOnMain = false;
	for (let i = 0; i < expr.length; i += 1) {
		if (expr[i]?.text === "." && expr[i + 2]?.text === ".") {
			const group = expr[i + 1]?.text;
			const field = expr[i + 3]?.text ?? "";
			if (group === "text" && field === "one") hasTextOne = true;
			else if (group === "text" && field === "on_main") hasOnMain = true;
			else if (group === "status" && SOLID_STATUS_FIELDS.has(field)) hasStatus = true;
		}
		const prev = expr[i - 1]?.text ?? "";
		const next = expr[i + 1]?.text ?? "";
		if (prev !== "." && prev !== ":" && next !== ":" && next !== "(") {
			const bound = bindings.get(expr[i]!.text);
			if (bound === "text_one") hasTextOne = true;
			else if (bound === "status") hasStatus = true;
			else if (bound === "on_main") hasOnMain = true;
		}
	}
	const hasBadBg = hasTextOne || hasStatus;
	if (hasBadBg && hasOnMain) return null;
	if (hasOnMain) return "on_main";
	if (hasStatus) return "status";
	if (hasTextOne) return "text_one";
	return null;
}

/** Collects every `(...)` tuple slice of arity `arity` inside `slice` (used for `if`/`match` tuple arms). */
function collectTuplesOfArity(slice: readonly RustToken[], arity: number): RustToken[][][] {
	const found: RustToken[][][] = [];
	for (let i = 0; i < slice.length; i += 1) {
		if (slice[i]!.text !== "(") continue;
		const prev = slice[i - 1]?.text ?? "";
		if (/^[A-Za-z_]\w*$/.test(prev) && !["if", "else", "match", "return", "Some"].includes(prev)) continue;
		let depth = 1;
		let end = i + 1;
		for (; end < slice.length && depth > 0; end += 1) {
			if (slice[end]!.text === "(") depth += 1;
			else if (slice[end]!.text === ")") depth -= 1;
		}
		if (depth !== 0) continue;
		const parts = splitTopLevelTuple(slice.slice(i, end));
		if (parts && parts.length === arity) {
			found.push(parts);
		}
	}
	return found;
}

/** Records `let` bindings from a full statement (direct, destructured, or `if`/`match`/block RHS). Returns true only for pure direct tuple destructuring `let (a, b) = (e0, e1)`. */
function recordLetBindings(stmt: readonly RustToken[], bindings: Map<string, TokenRole>): boolean {
	if (stmt[0]?.text !== "let") return false;
	let eq = -1;
	let depth = 0;
	for (let i = 1; i < stmt.length; i += 1) {
		const t = stmt[i]!.text;
		if (t === "(" || t === "[" || t === "{") depth += 1;
		else if (t === ")" || t === "]" || t === "}") depth -= 1;
		else if (t === "=" && depth === 0 && stmt[i + 1]?.text !== "=" && stmt[i + 1]?.text !== ">") {
			eq = i;
			break;
		}
	}
	if (eq < 2 || eq + 1 >= stmt.length) return false;
	const lhs = stmt.slice(1, eq);
	const rhs = stmt.slice(eq + 1);
	const identOf = (pat: readonly RustToken[]) => {
		const clean = pat.filter((t) => t.text !== "mut");
		const colon = clean.findIndex((t) => t.text === ":");
		const head = colon >= 0 ? clean.slice(0, colon) : clean;
		return head.length === 1 && /^[A-Za-z_]\w*$/.test(head[0]!.text) && head[0]!.text !== "_" ? head[0]!.text : null;
	};

	const lhsParts = splitTopLevelTuple(lhs);
	if (lhsParts) {
		const directRhs = splitTopLevelTuple(rhs);
		if (directRhs && directRhs.length === lhsParts.length) {
			for (let i = 0; i < lhsParts.length; i += 1) {
				const name = identOf(lhsParts[i]!);
				if (!name) continue;
				const role = exprTokenRole(directRhs[i]!, bindings);
				if (role) bindings.set(name, role);
				else bindings.delete(name);
			}
			return true;
		}
		const tuples = collectTuplesOfArity(rhs, lhsParts.length);
		if (tuples.length > 0) {
			for (let i = 0; i < lhsParts.length; i += 1) {
				const name = identOf(lhsParts[i]!);
				if (!name) continue;
				const slotTokens = tuples.flatMap((tuple) => tuple[i]!);
				const role = exprTokenRole(slotTokens, bindings);
				if (role) bindings.set(name, role);
				else bindings.delete(name);
			}
		}
		return false;
	}

	const name = identOf(lhs);
	if (name) {
		const role = exprTokenRole(rhs, bindings);
		if (role) bindings.set(name, role);
		else bindings.delete(name);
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
			let badBgAt = -1;
			let onMainAt = -1;
			let hasMainKey = false;
			let hasCustomFill = false;
			let isInkBlend = false;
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
				if (seg[i]?.text === "KeyKind" && seg[i + 1]?.text === ":" && seg[i + 2]?.text === ":" && seg[i + 3]?.text === "Tile") {
					hasMainKey = true;
				}
				if (seg[i]?.text === "." && seg[i + 1]?.text === "fill" && seg[i + 2]?.text === "(") {
					hasCustomFill = true;
				}
				if (seg[i]?.text === "." && seg[i + 1]?.text === "interpolate" && seg[i + 2]?.text === "(") {
					isInkBlend = true;
				}
				const prev = seg[i - 1]?.text ?? "";
				const next = seg[i + 1]?.text ?? "";
				if (prev !== "." && prev !== ":" && next !== ":" && next !== "(") {
					const bound = bindings.get(seg[i]!.text);
					if (bound === "text_one" || bound === "status") badBgAt = badBgAt < 0 ? seg[i]!.at : badBgAt;
					else if (bound === "on_main") onMainAt = onMainAt < 0 ? seg[i]!.at : onMainAt;
				}
			}
			if (badBgAt >= 0 && onMainAt >= 0 && !isInkBlend && (!hasMainKey || hasCustomFill)) {
				lines.add(lineNumberAt(text, Math.min(badBgAt, onMainAt)));
			}
		};

		const checkBranchFreeSegments = (slice: readonly RustToken[]) => {
			let segStart = 0;
			for (let i = 0; i < slice.length; i += 1) {
				const t = slice[i]!.text;
				const isArrow = t === "=" && slice[i + 1]?.text === ">";
				if (t === ";" || t === "{" || t === "}" || t === "else" || isArrow) {
					checkSegment(slice.slice(segStart, i));
					segStart = isArrow ? i + 2 : i + 1;
					if (isArrow) i += 1;
				}
			}
			checkSegment(slice.slice(segStart));
		};

		// Strip the function body's enclosing `{ ... }` so top-level statements sit at depth 0,
		// letting multi-branch `let` bindings propagate across `if`/`match`/block RHS before
		// checking branch-free segments.
		const inner = body[0]?.text === "{" && body[body.length - 1]?.text === "}" ? body.slice(1, -1) : body;
		let stmtStart = 0;
		let depth = 0;
		const handleStmt = (stmt: readonly RustToken[]) => {
			if (stmt.length === 0) return;
			if (recordLetBindings(stmt, bindings)) return;
			checkBranchFreeSegments(stmt);
		};
		for (let i = 0; i < inner.length; i += 1) {
			const t = inner[i]!.text;
			if (t === "(" || t === "[" || t === "{") depth += 1;
			else if (t === ")" || t === "]" || t === "}") depth = Math.max(0, depth - 1);
			else if (t === ";" && depth === 0) {
				handleStmt(inner.slice(stmtStart, i));
				stmtStart = i + 1;
			}
		}
		handleStmt(inner.slice(stmtStart));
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

describe("top-bar tiles, its one lit thing, and contrast pairings", () => {
	it("catches Row/glob/icon violations, a forbidden .fill(), and bad on_main pairings", () => {
		const badBar = [
			"use crate::kit::keys::KeyKind::{Bar, Row};",
			"use crate::kit::keys::KeyKind::*;",
			'fn a() { let _ = Key::new(ctl("head", "title"), KeyKind::Row); }',
			'fn b() { let _ = keys::icon("head", "x", glyph, cx); }',
			'fn c() { let _ = icon("head", "x", glyph, cx); }',
			'fn ok() { let _ = Key::new(ctl("head", "title"), KeyKind::Bar); let _ = x.icon(); let _ = "KeyKind::Row"; }',
		].join("\n");
		assert.deepEqual(forbiddenTopBarKeyLines(badBar), [
			"line 1: KeyKind::{..., Row}",
			"line 2: KeyKind::*",
			"line 3: KeyKind::Row",
			"line 4: keys::icon(...)",
			"line 5: icon(...)",
		]);

		assert.deepEqual(forbiddenTopBarKeyLines("fn t() { Key::new(id, KeyKind::Tile); Key::new(id, KeyKind::Quiet); }"), ["line 1: KeyKind::Tile", "line 1: KeyKind::Quiet"]);
		assert.deepEqual(barTileLines("fn a() {}\nfn b() { Key::new(id, KeyKind::BarTile); } // KeyKind::BarTile"), [2]);
		assert.deepEqual(litGlassLines("fn a() { backdrop(tokens.glass.lit); let _ = \"glass.lit\"; }\nfn b() { tokens.glass.tile; }"), [1]);
		const litSample = ["fn a() { trigger.selected(open); }", "fn b() { key.fill(bg); }", "fn c() { key.tip(on); }"].join("\n");
		assert.deepEqual(secondLitLines(litSample), ["line 1: .selected(...)", "line 2: .fill(...)"]);
		const openSample = [
			"fn lit() { let trigger = Key::new(id, KeyKind::Bar).tip(\"More\"); menu::hanging(id, trigger, a, items, window, cx) }",
			"fn pressed() { let trigger = Key::new(id, KeyKind::Bar).w(px(28.)).pressed_while_open(); menu::hanging(id, trigger, a, items, window, cx) }",
			"fn no_menu() { Key::new(id, KeyKind::Bar).on_click(go) }",
			"fn other_kind() { let trigger = bar_tile::words(p, t, w, cx); menu::hanging(id, trigger, a, items, window, cx) }",
		].join("\n");
		assert.deepEqual(litOpenKeyLines(openSample), [1]);

		const pairSample = [
			"fn bad_tuple() { let _ = (tokens.text.one, tokens.text.on_main); }",
			"fn bad_check() { let _ = (tokens.text.one, Some(Icon::new(Check).text_color(tokens.text.on_main))); }",
			"fn bad_status_tuple() { let _ = (tokens.status.right, tokens.text.on_main); }",
			"fn bad_status_soon() { let bg = tokens.status.soon; let fg = tokens.text.on_main; let _ = div().bg(bg).child(Words::new(\"Part\", Role::Small, fg)); }",
			"fn bad_let_text_one() { let bg = tokens.text.one; let fg = tokens.text.on_main; let _ = div().bg(bg).child(Words::new(\"1\", Role::Small, fg)); }",
			"fn bad_let_status() { let bg = tokens.status.wrong; let fg = tokens.text.on_main; let _ = div().bg(bg).child(Words::new(\"No\", Role::Small, fg)); }",
			"fn bad_destructure_paired() { let (bg, fg) = (tokens.text.one, tokens.text.on_main); let _ = div().bg(bg).text_color(fg); }",
			"fn bad_choice_verdict(ok: bool) { let fg = tokens.text.on_main; let (said, bg) = if ok { (\"Right\", tokens.status.right) } else { (\"Wrong\", tokens.status.wrong) }; let _ = div().bg(bg).child(Words::new(said, Role::Small, fg)); }",
			"fn bad_main_custom_fill() { let _ = Key::new(id, KeyKind::Tile).fill(tokens.text.one).child(Words::new(\"Go\", Role::MainKey, tokens.text.on_main)); }",
			"fn ok_destructure_unrelated() { let (a, b) = (t.text.one, t.text.on_main); let _ = Words::new(\"Hi\", Role::Body, a); let _ = Key::new(id, KeyKind::Tile).child(Words::new(\"Go\", Role::MainKey, b)); }",
			"fn ok_branch(picked: bool) { let fg = if picked { tokens.text.on_main } else { tokens.text.one }; }",
			"fn ok_match(m: M) { let _ = match m { M::A => tokens.text.one, M::B => tokens.text.on_main }; }",
			"fn ok_fixed() { let _ = (tokens.text.one, tokens.surface.page); let _ = (tokens.status.right, tokens.on_status()); }",
		].join("\n");
		assert.deepEqual(badOnMainPairingLines(pairSample), [1, 2, 3, 4, 5, 6, 7, 8, 9]);

		assert.equal(hasHoverContrastMod("mod home_keys;\nmod hover_contrast;\nmod rules;"), true);
		assert.equal(hasHoverContrastMod("// mod hover_contrast;\nmod rules;"), false);
	});

	it("keeps every top-bar module to bar tiles: no Row, Tile or Quiet keys, glob imports or keys::icon()", () => {
		const checked: string[] = [];
		const hits: string[] = [];
		for (const { file, text, code } of appSources()) {
			if (!isTopBarModule(file)) continue;
			checked.push(file);
			for (const hit of forbiddenTopBarKeyLines(text, barCode(file, text, code))) {
				hits.push(`${file}: ${hit} is forbidden in top-bar modules; use kit::bar_tile`);
			}
		}
		for (const expected of TOP_BAR_EXACT) {
			assert.ok(checked.includes(expected), `expected top-bar module missing: ${expected}`);
		}
		assert.ok(checked.some((file) => file.startsWith(TOP_BAR_DIR)), `no files found under ${TOP_BAR_DIR}`);
		assert.deepEqual(hits, [], hits.join("\n"));
	});

	it("builds every bar tile in kit/bar_tile.rs", () => {
		const hits: string[] = [];
		let home = 0;
		for (const { file, text, code } of appSources()) {
			const lines = barTileLines(text, code);
			if (file === BAR_TILE_HOME) home = lines.length;
			else if (!KEY_KIND_FILES.has(file)) hits.push(...lines.map((line) => `${file}:${line}: build a bar tile with kit::bar_tile`));
		}
		assert.ok(home > 0, `${BAR_TILE_HOME} must build the bar's tiles`);
		assert.deepEqual(hits, [], hits.join("\n"));
	});

	it("draws the bar's one lit thing, the open tab's lit glass, in top_bar/lit.rs only", () => {
		const hits: string[] = [];
		let home = 0;
		for (const { file, text, code } of appSources()) {
			if (!isTopBarModule(file)) continue;
			const bar = barCode(file, text, code);
			const lines = litGlassLines(text, bar);
			if (file === LIT_HOME) home = lines.length;
			else hits.push(...lines.map((line) => `${file}:${line}: the lit glass is drawn by top_bar/lit.rs`));
			if (file === MENU_ROW) continue;
			hits.push(...secondLitLines(text, bar).map((hit) => `${file}: ${hit} would light a second thing in the bar`));
			hits.push(...litOpenKeyLines(text, bar).map((line) => `${file}:${line}: a key whose menu opens shows .pressed_while_open(), or its open menu lights it`));
		}
		assert.equal(home, 1, `${LIT_HOME} must draw the lit glass once`);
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
