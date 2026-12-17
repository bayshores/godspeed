/**
 * Guardrails for gpui scroll and per-frame performance in `crates/app/src/`:
 * 1. `PopupRegistry` registration in `crates/app/src/kit/popup/mod.rs` stays O(1) on existing keys
 *    instead of scanning every popup with `.retain(...)` on every frame.
 * 2. High-count list row renderers, loops and iterator closures (`.map`, `.for_each`, `.flat_map`,
 *    `.filter_map`) use `menu::menu_lazy` instead of eager `menu::menu`, so
 *    closed rows allocate no menu items or closures.
 * 3. Nested loops that call `paint_quad` (or a quad-painting helper) have their outermost loop
 *    wrapped in `paint_layer`, apart from the bounded tiny bitmaps listed in
 *    `tests/repo/exceptions/gpui-scroll-perf.json`.
 * 4. `crates/app/src/kit/placeholder.rs` and the stepped widgets in `crates/app/src/kit/pencil.rs`
 *    (`PencilLine`, `BrailleSpinner`) wake on timers instead of calling `request_animation_frame`.
 * 5. `crates/app/src/layout_check/scroll_perf.rs` stays wired into
 *    `crates/app/src/layout_check/mod.rs` and exercises Progress, Files, Home, Settings and the
 *    Graph's All facts.
 * 6. `crates/app/src/layout_check/motion_perf.rs` stays wired in too and measures every move of a
 *    long chat: a reply streaming in, a check arriving, the sidebar and a change of page.
 */
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import path from "node:path";
import { describe, it } from "node:test";
import { appCodeWithStrings, appSources, readAppCode, readRust, rustFiles, rustFunctions, rustTokens, type RustToken, topLevelItems } from "./rust-source.ts";

const root = path.resolve(import.meta.dirname, "../..");
const EXCEPTIONS = "tests/repo/exceptions/gpui-scroll-perf.json";
const POPUP_MOD = "crates/app/src/kit/popup/mod.rs";
const PLACEHOLDER = "crates/app/src/kit/placeholder.rs";
const PENCIL = "crates/app/src/kit/pencil.rs";
const LAYOUT_CHECK_MOD = "crates/app/src/layout_check/mod.rs";
const SCROLL_PERF = "crates/app/src/layout_check/scroll_perf.rs";
const MOTION_PERF = "crates/app/src/layout_check/motion_perf.rs";

const ROW_MENU_FILES = new Set([
	"crates/app/src/kit/one_window/file_row.rs",
	"crates/app/src/kit/one_window/middle_sheet.rs",
	"crates/app/src/kit/one_window/files_column.rs",
]);

const STEPPED_PENCIL_IMPLS = ["impl RenderOnce for PencilLine", "impl RenderOnce for BrailleSpinner"];
const SCROLL_PERF_PAGES = ["Progress", "Files", "Unsorted", "Settings", "All facts"];
const MOTION_PERF_MOVES = ["Reply streams in", "Check arrives", "Sidebar closes, opens", "Page, then space"];

type Span = readonly [from: number, to: number];

/** The 1-based line number of character offset `at` in `text`. */
function lineOf(text: string, at: number): number {
	return text.slice(0, at).split("\n").length;
}

/** Matching `{`/`}` and `(`/`)` token indices across `tokens`. */
function matchingPairs(tokens: RustToken[]): { braces: Map<number, number>; parens: Map<number, number> } {
	const braces = new Map<number, number>();
	const parens = new Map<number, number>();
	const openBraces: number[] = [];
	const openParens: number[] = [];
	tokens.forEach((token, i) => {
		if (token.text === "{") openBraces.push(i);
		else if (token.text === "}" && openBraces.length > 0) braces.set(openBraces.pop()!, i);
		else if (token.text === "(") openParens.push(i);
		else if (token.text === ")" && openParens.length > 0) parens.set(openParens.pop()!, i);
	});
	return { braces, parens };
}

/** Token spans `[openParen, closeParen]` of every `.paint_layer(...)` call in `tokens`. */
function paintLayerSpans(tokens: RustToken[], parens: Map<number, number>): Span[] {
	const spans: Span[] = [];
	for (let i = 0; i + 2 < tokens.length; i++) {
		if (tokens[i]!.text === "." && tokens[i + 1]!.text === "paint_layer" && tokens[i + 2]!.text === "(") {
			const close = parens.get(i + 2);
			if (close !== undefined) spans.push([i + 2, close]);
		}
	}
	return spans;
}

const ITER_CLOSURE_METHODS = new Set(["map", "for_each", "flat_map", "filter_map"]);

/** Token spans `[openParen, closeParen]` of `.map(|...| ...)`, `.for_each(...)`, `.flat_map(...)` and `.filter_map(...)` closures. */
function iterClosureSpans(tokens: RustToken[], parens: Map<number, number>): Span[] {
	const spans: Span[] = [];
	for (let i = 0; i + 3 < tokens.length; i++) {
		if (tokens[i]!.text !== "." || !ITER_CLOSURE_METHODS.has(tokens[i + 1]!.text) || tokens[i + 2]!.text !== "(") continue;
		const startsClosure = tokens[i + 3]!.text === "|" || (tokens[i + 3]!.text === "move" && tokens[i + 4]?.text === "|");
		if (!startsClosure) continue;
		const close = parens.get(i + 2);
		if (close !== undefined) spans.push([i + 2, close]);
	}
	return spans;
}

/**
 * Token spans `[openBrace, closeBrace]` of every `for`, `while` and `loop` body in `tokens`.
 * Skips `impl Trait for Type` headers, higher-ranked `for<'a>` bounds, and struct patterns inside
 * `for` or `while let` headers.
 */
function loopBodySpans(tokens: RustToken[], braces: Map<number, number>): Span[] {
	const spans: Span[] = [];
	for (let i = 0; i < tokens.length; i++) {
		const word = tokens[i]!.text;
		if (word === "impl" && ["}", ";", "{", "]", "unsafe", undefined].includes(tokens[i - 1]?.text)) {
			// Advance to the `{` opening the impl block so `impl Trait for Type` is not read as a loop.
			let depth = 0;
			let at = i + 1;
			while (at < tokens.length) {
				const mark = tokens[at]!.text;
				if (mark === "(" || mark === "[" || mark === "<") depth++;
				else if ((mark === ")" || mark === "]" || mark === ">") && depth > 0) depth--;
				else if (depth === 0 && (mark === "{" || mark === ";")) break;
				at++;
			}
			i = at;
			continue;
		}
		if (word === "loop") {
			const open = i + 1;
			const close = tokens[open]?.text === "{" ? braces.get(open) : undefined;
			if (close !== undefined) spans.push([open, close]);
			continue;
		}
		if (word === "for") {
			if (tokens[i + 1]?.text === "<") continue;
			let depth = 0;
			let at = i + 1;
			while (at < tokens.length) {
				const mark = tokens[at]!.text;
				if ("([{".includes(mark)) depth++;
				else if (")]}".includes(mark)) {
					if (depth === 0) break;
					depth--;
				} else if (depth === 0 && (mark === "in" || mark === ";")) {
					break;
				}
				at++;
			}
			if (tokens[at]?.text !== "in") continue;
			let exprDepth = 0;
			for (at++; at < tokens.length; at++) {
				const mark = tokens[at]!.text;
				if (mark === "(" || mark === "[") exprDepth++;
				else if ((mark === ")" || mark === "]") && exprDepth > 0) exprDepth--;
				else if (exprDepth === 0 && mark === ";") break;
				else if (exprDepth === 0 && mark === "{") {
					const close = braces.get(at);
					if (close !== undefined) spans.push([at, close]);
					break;
				}
			}
			continue;
		}
		if (word === "while") {
			let exprDepth = 0;
			let inLetPattern = false;
			for (let at = i + 1; at < tokens.length; at++) {
				const mark = tokens[at]!.text;
				if (mark === "(" || mark === "[") {
					exprDepth++;
				} else if ((mark === ")" || mark === "]") && exprDepth > 0) {
					exprDepth--;
				} else if (exprDepth === 0 && mark === "let") {
					inLetPattern = true;
				} else if (
					exprDepth === 0 &&
					inLetPattern &&
					mark === "=" &&
					!["=", "!", "<", ">"].includes(tokens[at - 1]?.text ?? "") &&
					!["=", ">"].includes(tokens[at + 1]?.text ?? "")
				) {
					inLetPattern = false;
				} else if (exprDepth === 0 && mark === ";") {
					break;
				} else if (exprDepth === 0 && mark === "{") {
					const close = braces.get(at);
					if (close === undefined) break;
					if (inLetPattern) {
						at = close;
					} else {
						spans.push([at, close]);
						break;
					}
				}
			}
		}
	}
	return spans;
}

/**
 * Checks `fn register` in `kit/popup/mod.rs` for O(N^2) registry scans: if `.retain(` appears,
 * an existing-key fast path (`get_mut` or `contains_key` with an early `return`) must precede it
 * and `.retain(` must sit inside a conditional block.
 */
function popupRegisterIssues(text: string, code = readAppCode(text).code): string[] {
	const register = rustFunctions(rustTokens(text, code)).find((fn) => fn.name === "register");
	if (!register) return ["fn register not found in crates/app/src/kit/popup/mod.rs"];
	const body = register.body;
	const retainPositions: { index: number; depth: number; line: number }[] = [];
	let depth = 0;
	for (let i = 0; i < body.length; i++) {
		const tok = body[i]!.text;
		if (tok === "{") depth++;
		else if (tok === "}") depth--;
		if (tok === "." && body[i + 1]?.text === "retain" && body[i + 2]?.text === "(") {
			retainPositions.push({ index: i, depth, line: lineOf(text, body[i]!.at) });
		}
	}
	if (retainPositions.length === 0) return [];
	const issues: string[] = [];
	for (const retain of retainPositions) {
		const before = body.slice(0, retain.index);
		const lookupAt = before.findIndex((tok, i) => (tok.text === "get_mut" || tok.text === "contains_key") && before[i + 1]?.text === "(");
		const returnAfterLookup = lookupAt >= 0 && before.slice(lookupAt + 1).some((tok) => tok.text === "return");
		if (!returnAfterLookup) {
			issues.push(`line ${retain.line}: .retain(...) runs without an existing-key get_mut/contains_key early return before it`);
		}
		if (retain.depth < 2) {
			issues.push(`line ${retain.line}: .retain(...) is unconditional inside fn register; guard pruning behind a size threshold`);
		}
	}
	return issues;
}

/**
 * Finds eager `menu::menu(` or `menu::menu_headed(` calls in high-count list row renderers, inside
 * any loop, or inside an iterator closure (`.map`, `.for_each`, `.flat_map`, `.filter_map`) across
 * `crates/app/src/`.
 */
function eagerRowMenus(file: string, text: string, code = readAppCode(text).code): string[] {
	const tokens = rustTokens(text, code);
	const { braces, parens } = matchingPairs(tokens);
	const loops = loopBodySpans(tokens, braces);
	const closures = iterClosureSpans(tokens, parens);
	const inRowFile = ROW_MENU_FILES.has(file);
	const importsMenuFn = /\buse\s+[^;]*\bmenu\s*::\s*(?:\{[^}]*\b(?:menu|menu_headed)\b|(?:menu|menu_headed)\b)/.test(code);
	const hits: string[] = [];
	for (let i = 0; i + 1 < tokens.length; i++) {
		let call: string | undefined;
		if (
			tokens[i]!.text === "menu" &&
			tokens[i + 1]?.text === ":" &&
			tokens[i + 2]?.text === ":" &&
			(tokens[i + 3]?.text === "menu" || tokens[i + 3]?.text === "menu_headed") &&
			tokens[i + 4]?.text === "("
		) {
			call = `menu::${tokens[i + 3]!.text}(`;
		} else if (
			importsMenuFn &&
			(tokens[i]!.text === "menu" || tokens[i]!.text === "menu_headed") &&
			tokens[i + 1]?.text === "(" &&
			![".", ":", "fn"].includes(tokens[i - 1]?.text ?? "")
		) {
			call = `${tokens[i]!.text}(`;
		}
		if (!call) continue;
		const inLoop = loops.some(([from, to]) => from < i && i < to);
		const inClosure = closures.some(([from, to]) => from < i && i < to);
		if (inRowFile || inLoop || inClosure) {
			const why = inRowFile ? "row renderer" : inLoop ? "loop" : "iterator closure";
			hits.push(`${file}:${lineOf(text, tokens[i]!.at)} ${call} in ${why} (use menu::menu_lazy)`);
		}
	}
	return hits;
}

/**
 * Finds `paint_quad(` or `paint_rect(` calls nested inside two or more loops whose outermost loop
 * is not wrapped by an enclosing `.paint_layer(...)`.
 */
function unlayeredNestedPaintQuads(text: string, code = readAppCode(text).code): string[] {
	const tokens = rustTokens(text, code);
	const { braces, parens } = matchingPairs(tokens);
	const layers = paintLayerSpans(tokens, parens);
	const loops = loopBodySpans(tokens, braces);
	const hits: string[] = [];
	for (let i = 0; i + 1 < tokens.length; i++) {
		let call: string | undefined;
		if (tokens[i]!.text === "." && tokens[i + 1]?.text === "paint_quad" && tokens[i + 2]?.text === "(") {
			call = ".paint_quad(";
		} else if (tokens[i]!.text === "paint_rect" && tokens[i + 1]?.text === "(" && tokens[i - 1]?.text !== "fn") {
			call = "paint_rect(";
		}
		if (!call) continue;
		const enclosing = loops.filter(([from, to]) => from < i && i < to);
		if (enclosing.length >= 2) {
			const outermost = enclosing.reduce((outer, span) => (span[0] < outer[0] ? span : outer));
			const layered = layers.some(([layerFrom, layerTo]) => layerFrom < outermost[0] && outermost[1] < layerTo);
			if (!layered) {
				hits.push(`line ${lineOf(text, tokens[i]!.at)} ${call} at loop depth ${enclosing.length} without outer paint_layer`);
			}
		}
	}
	return hits;
}

/** Finds `.request_animation_frame(` calls in `text` (production code). */
function requestAnimationFrames(text: string, code = readAppCode(text).code): number[] {
	const tokens = rustTokens(text, code);
	const lines: number[] = [];
	for (let i = 0; i + 2 < tokens.length; i++) {
		if (tokens[i]!.text === "." && tokens[i + 1]!.text === "request_animation_frame" && tokens[i + 2]!.text === "(") {
			lines.push(lineOf(text, tokens[i]!.at));
		}
	}
	return lines;
}

/** Checks that `impl RenderOnce for PencilLine` and `BrailleSpinner` do not poll `request_animation_frame`. */
function steppedPencilIssues(text: string, code = readAppCode(text).code): string[] {
	const items = topLevelItems(code);
	const issues: string[] = [];
	for (const implName of STEPPED_PENCIL_IMPLS) {
		const impl = items.find((item) => item.kind === "impl" && item.name === implName);
		if (!impl) {
			issues.push(`${implName} not found in ${PENCIL}`);
			continue;
		}
		if (/\.\s*request_animation_frame\s*\(/.test(impl.text)) {
			issues.push(`${implName} (line ${impl.line}) calls request_animation_frame; wake on step timers via wake_at`);
		}
	}
	return issues;
}

/** Checks that `scroll_perf` stays declared in `layout_check/mod.rs` and measures every benchmark page. */
function scrollPerfWiringIssues(modText: string, perfText: string): string[] {
	const issues: string[] = [];
	if (!/\bmod\s+scroll_perf\s*;/.test(readRust(modText).code)) {
		issues.push(`${LAYOUT_CHECK_MOD} does not declare \`mod scroll_perf;\``);
	}
	const perfCode = readRust(perfText).code;
	if (!/#\[\s*test\s*\]/.test(perfCode)) {
		issues.push(`${SCROLL_PERF} has no #[test] function`);
	}
	const active = appCodeWithStrings(perfText, perfCode);
	for (const page of SCROLL_PERF_PAGES) {
		const pattern = new RegExp(`\\bmeasure_scroll\\s*\\([\\s\\S]{0,160}"${page}\\b`);
		if (!pattern.test(active)) {
			issues.push(`${SCROLL_PERF} does not measure scroll performance for ${page}`);
		}
	}
	return issues;
}

/** Checks that `motion_perf` stays declared in `layout_check/mod.rs` and measures every move. */
function motionPerfWiringIssues(modText: string, perfText: string): string[] {
	const issues: string[] = [];
	if (!/\bmod\s+motion_perf\s*;/.test(readRust(modText).code)) {
		issues.push(`${LAYOUT_CHECK_MOD} does not declare \`mod motion_perf;\``);
	}
	const perfCode = readRust(perfText).code;
	if (!/#\[\s*test\s*\]/.test(perfCode)) {
		issues.push(`${MOTION_PERF} has no #[test] function`);
	}
	const active = appCodeWithStrings(perfText, perfCode);
	for (const move of MOTION_PERF_MOVES) {
		if (!new RegExp(`\\bRun::\\w+\\(\\s*"${move}"\\s*\\)`).test(active)) {
			issues.push(`${MOTION_PERF} does not measure ${move}`);
		}
	}
	return issues;
}

describe("gpui scroll and frame performance guardrails", () => {
	const sources = appSources().filter(({ file }) => file.startsWith("crates/app/src/"));
	const byFile = new Map(sources.map((source) => [source.file, source]));

	it("keeps PopupRegistry::register O(1) on existing keys", () => {
		const popup = byFile.get(POPUP_MOD);
		assert.ok(popup, `${POPUP_MOD} not found`);
		assert.deepEqual(popupRegisterIssues(popup.text, popup.code), [], `${POPUP_MOD} regressed to O(N^2) popup registration`);
	});

	it("forbids eager menu::menu in high-count row renderers and loops", () => {
		for (const file of ROW_MENU_FILES) {
			assert.ok(byFile.has(file), `expected row renderer ${file} to exist`);
		}
		const violations = sources.flatMap(({ file, text, code }) => eagerRowMenus(file, text, code));
		assert.deepEqual(
			violations,
			[],
			`Eager menu::menu calls allocate items and closures on every closed row per scroll frame; switch to menu::menu_lazy:\n${violations.join("\n")}`,
		);
	});

	it("wraps nested-loop paint_quad and paint_rect calls in paint_layer, apart from listed bitmaps", () => {
		const allowed = JSON.parse(readFileSync(path.join(root, EXCEPTIONS), "utf-8")) as Record<string, number>;
		const found: Record<string, string[]> = {};
		for (const { file, text, code } of sources) {
			const hits = unlayeredNestedPaintQuads(text, code);
			if (hits.length > 0) found[file] = hits;
		}
		for (const [file, hits] of Object.entries(found)) {
			assert.ok(
				hits.length <= (allowed[file] ?? 0),
				`${file}: wrap nested-loop quad painting in window.paint_layer(...) or cache a RenderImage tile: ${hits.join(" | ")}`,
			);
		}
		for (const [file, count] of Object.entries(allowed)) {
			assert.equal(
				found[file]?.length ?? 0,
				count,
				`${file} is listed ${count} times in ${EXCEPTIONS} but has ${found[file]?.length ?? 0}: lower the list`,
			);
		}
	});

	it("keeps placeholder delay and stepped pencil widgets off request_animation_frame", () => {
		const placeholder = byFile.get(PLACEHOLDER);
		assert.ok(placeholder, `${PLACEHOLDER} not found`);
		assert.deepEqual(
			requestAnimationFrames(placeholder.text, placeholder.code),
			[],
			`${PLACEHOLDER} must wake with wake_at instead of polling request_animation_frame during its invisible delay`,
		);
		const pencil = byFile.get(PENCIL);
		assert.ok(pencil, `${PENCIL} not found`);
		assert.deepEqual(steppedPencilIssues(pencil.text, pencil.code), []);
	});

	it("keeps layout_check::scroll_perf wired in and covering every benchmark page", () => {
		const allRust = new Map(rustFiles().map((entry) => [entry.file, entry.text]));
		const modText = allRust.get(LAYOUT_CHECK_MOD);
		const perfText = allRust.get(SCROLL_PERF);
		assert.ok(modText, `${LAYOUT_CHECK_MOD} not found`);
		assert.ok(perfText, `${SCROLL_PERF} not found`);
		assert.deepEqual(scrollPerfWiringIssues(modText, perfText), []);
	});

	it("keeps layout_check::motion_perf wired in and measuring every move", () => {
		const allRust = new Map(rustFiles().map((entry) => [entry.file, entry.text]));
		const modText = allRust.get(LAYOUT_CHECK_MOD);
		const perfText = allRust.get(MOTION_PERF);
		assert.ok(modText, `${LAYOUT_CHECK_MOD} not found`);
		assert.ok(perfText, `${MOTION_PERF} not found`);
		assert.deepEqual(motionPerfWiringIssues(modText, perfText), []);
	});
});

describe("gpui scroll-perf guardrail readers", () => {
	it("catches unconditional or misordered retain in PopupRegistry::register and allows O(1) fast paths", () => {
		const unconditional = [
			"fn register(id: &SharedString, state: &Entity<PopupState>, parent: EntityId, cx: &mut App) {",
			"\tlet registry = cx.global_mut::<PopupRegistry>();",
			"\tregistry.0.retain(|_, (weak, _)| weak.upgrade().is_some());",
			"\tregistry.0.insert(id.clone(), (state.downgrade(), parent));",
			"}",
		].join("\n");
		assert.equal(popupRegisterIssues(unconditional).length, 2);

		const retainBeforeLookup = [
			"fn register(id: &SharedString, state: &Entity<PopupState>, parent: EntityId, cx: &mut App) {",
			"\tlet registry = cx.global_mut::<PopupRegistry>();",
			"\tif registry.0.len() >= 64 {",
			"\t\tregistry.0.retain(|_, (weak, _)| weak.upgrade().is_some());",
			"\t}",
			"\tif let Some(entry) = registry.0.get_mut(id.as_ref()) { return; }",
			"\tregistry.0.insert(id.clone(), (state.downgrade(), parent));",
			"}",
		].join("\n");
		assert.equal(popupRegisterIssues(retainBeforeLookup).length, 1);

		const fastPath = [
			"fn register(id: &SharedString, state: &Entity<PopupState>, parent: EntityId, cx: &mut App) {",
			"\tlet registry = cx.global_mut::<PopupRegistry>();",
			"\tif let Some(entry) = registry.0.get_mut(id.as_ref()) {",
			"\t\t*entry = (state.downgrade(), parent);",
			"\t\treturn;",
			"\t}",
			"\tif registry.0.len() >= 64 {",
			"\t\tregistry.0.retain(|_, (weak, _)| weak.upgrade().is_some());",
			"\t}",
			"\tregistry.0.insert(id.clone(), (state.downgrade(), parent));",
			"}",
		].join("\n");
		assert.deepEqual(popupRegisterIssues(fastPath), []);

		const noRetain = "fn register(id: &SharedString) { registry.0.insert(id.clone(), x); }";
		assert.deepEqual(popupRegisterIssues(noRetain), []);
	});

	it("catches eager menu::menu in row renderers and loops while allowing menu_lazy and single-trigger menus", () => {
		const rowCode = 'fn row_more() { menu::menu("row:1", trigger, Anchor::TopRight, items, window, cx); }';
		assert.equal(eagerRowMenus("crates/app/src/kit/one_window/files_column.rs", rowCode).length, 1);
		assert.deepEqual(eagerRowMenus("crates/app/src/kit/space_pick.rs", rowCode), []);

		const lazyRow = 'fn row_more() { menu::menu_lazy("row:1", trigger, Anchor::TopRight, move || items, window, cx); }';
		assert.deepEqual(eagerRowMenus("crates/app/src/kit/one_window/files_column.rs", lazyRow), []);

		const loopedMenu = 'fn list(rows: &[Row]) { for row in rows { menu::menu("id", trigger, Anchor::TopRight, items, window, cx); } }';
		assert.equal(eagerRowMenus("crates/app/src/kit/other.rs", loopedMenu).length, 1);

		const mappedMenu = 'fn list(rows: &[Row]) { let _ = rows.iter().map(|row| menu::menu("id", trigger, Anchor::TopRight, items, window, cx)); }';
		assert.equal(eagerRowMenus("crates/app/src/kit/other.rs", mappedMenu).length, 1);

		const forEachMenu = 'fn list(rows: &[Row]) { rows.iter().for_each(move |row| { menu::menu_headed("id", trigger, Anchor::TopRight, items, h, window, cx); }); }';
		assert.equal(eagerRowMenus("crates/app/src/kit/other.rs", forEachMenu).length, 1);

		const mappedLazy = 'fn list(rows: &[Row]) { let _ = rows.iter().map(|row| menu::menu_lazy("id", trigger, Anchor::TopRight, move || items, window, cx)); }';
		assert.deepEqual(eagerRowMenus("crates/app/src/kit/other.rs", mappedLazy), []);

		const testOnlyMenu = [
			"#[cfg(test)]",
			'fn helper() { menu::menu("row:1", trigger, Anchor::TopRight, items, window, cx); }',
		].join("\n");
		assert.deepEqual(eagerRowMenus("crates/app/src/kit/one_window/file_row.rs", testOnlyMenu), []);
	});

	it("catches unlayered nested paint_quad/paint_rect loops and ignores layered, single-loop and impl-for code", () => {
		const rawGrid = [
			"fn draw(window: &mut Window) {",
			"\tfor r in 0..12 {",
			"\t\tfor c in 0..600 {",
			"\t\t\twindow.paint_quad(fill(rect, color));",
			"\t\t}",
			"\t}",
			"}",
		].join("\n");
		assert.equal(unlayeredNestedPaintQuads(rawGrid).length, 1);

		const rawHelper = [
			"fn draw(window: &mut Window) {",
			"\twhile y < h {",
			"\t\twhile x < w {",
			"\t\t\tpaint_rect(window, origin, x, y, 2., 2., color);",
			"\t\t}",
			"\t}",
			"}",
		].join("\n");
		assert.equal(unlayeredNestedPaintQuads(rawHelper).length, 1);

		const middleLayerOnly = [
			"fn draw(window: &mut Window) {",
			"\tfor r in 0..12 {",
			"\t\twindow.paint_layer(|window| {",
			"\t\t\tfor c in 0..600 {",
			"\t\t\t\twindow.paint_quad(fill(rect, color));",
			"\t\t\t}",
			"\t\t});",
			"\t}",
			"}",
		].join("\n");
		assert.equal(unlayeredNestedPaintQuads(middleLayerOnly).length, 1);

		const innerLayerOnly = [
			"fn draw(window: &mut Window) {",
			"\tfor r in 0..12 {",
			"\t\tfor c in 0..600 {",
			"\t\t\twindow.paint_layer(|window| { window.paint_quad(fill(rect, color)); });",
			"\t\t}",
			"\t}",
			"}",
		].join("\n");
		assert.equal(unlayeredNestedPaintQuads(innerLayerOnly).length, 1);

		const whileLetStruct = [
			"fn draw(window: &mut Window) {",
			"\twhile let Some(Row { cells }) = rows.next() {",
			"\t\tfor cell in cells {",
			"\t\t\twindow.paint_quad(fill(cell, color));",
			"\t\t}",
			"\t}",
			"}",
		].join("\n");
		assert.equal(unlayeredNestedPaintQuads(whileLetStruct).length, 1);

		const layeredGrid = [
			"fn draw(window: &mut Window) {",
			"\twindow.paint_layer(|window| {",
			"\t\tfor r in 0..12 {",
			"\t\t\tfor c in 0..600 {",
			"\t\t\t\twindow.paint_quad(fill(rect, color));",
			"\t\t\t}",
			"\t\t}",
			"\t});",
			"}",
		].join("\n");
		assert.deepEqual(unlayeredNestedPaintQuads(layeredGrid), []);

		const implTraitSingleLoop = [
			"impl RenderOnce for Badge {",
			"\tfn render(self, window: &mut Window) {",
			"\t\tfor rect in rects {",
			"\t\t\twindow.paint_quad(fill(rect, color));",
			"\t\t}",
			"\t}",
			"}",
		].join("\n");
		assert.deepEqual(unlayeredNestedPaintQuads(implTraitSingleLoop), []);
	});

	it("catches request_animation_frame in placeholder and stepped pencil widgets and catches disconnected scroll_perf and motion_perf", () => {
		assert.equal(requestAnimationFrames("fn waiting(window: &mut Window) { window.request_animation_frame(); }").length, 1);
		assert.deepEqual(requestAnimationFrames("fn waiting(window: &mut Window) { wake_at(at, window, cx); }"), []);

		const badPencil = [
			"impl RenderOnce for PencilLine { fn render(self, window: &mut Window) { window.request_animation_frame(); } }",
			"impl RenderOnce for BrailleSpinner { fn render(self, window: &mut Window) { wake_at(at, window, cx); } }",
		].join("\n");
		assert.equal(steppedPencilIssues(badPencil).length, 1);

		const goodMod = "mod screens;\nmod scroll_perf;\n";
		const goodPerf = [
			"#[test]",
			"fn scroll_perf_baseline() {",
			'\tmeasure_scroll(&mut cx, window, "Progress (578 facts)", "a", "b");',
			'\tmeasure_scroll(&mut cx, window, "Files (251 files)", "a", "b");',
			'\tmeasure_scroll(&mut cx, window, "Unsorted (40 chats)", "a", "b");',
			'\tmeasure_scroll(&mut cx, window, "Settings (General)", "a", "b");',
			'\tmeasure_scroll(&mut cx, window, "All facts (538 facts)", "a", "b");',
			"}",
		].join("\n");
		assert.deepEqual(scrollPerfWiringIssues(goodMod, goodPerf), []);
		assert.equal(scrollPerfWiringIssues("// mod scroll_perf;\n", goodPerf).length, 1);
		assert.equal(scrollPerfWiringIssues(goodMod, '#[test]\nfn t() { measure_scroll(&mut cx, window, "Progress", "a", "b"); }').length, 4);

		const motionMod = "mod motion;\nmod motion_perf;\n";
		const motionPerf = ["#[test]", "fn motion_perf_baseline() {", ...MOTION_PERF_MOVES.map((move, at) => `\tlet mut run = Run::${at % 2 ? "new" : "in_the_chat"}("${move}");`), "}"].join("\n");
		assert.deepEqual(motionPerfWiringIssues(motionMod, motionPerf), []);
		assert.equal(motionPerfWiringIssues("mod motion;\n", motionPerf).length, 1);
		assert.equal(motionPerfWiringIssues(motionMod, '#[test]\nfn t() { Run::new("Check arrives"); }').length, 3);
	});
});
