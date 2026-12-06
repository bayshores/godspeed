/**
 * Inside GPUI prepaint callbacks (`.on_prepaint(...)`, `.on_children_prepainted(...)`,
 * `Element::prepaint`, `canvas(prepaint_cb, ...)`, and helpers called from them), the window is
 * in `DrawPhase::Prepaint`: both `window.refresh()` (`not_drawing()` is false) and `cx.notify()`
 * (`draw_phase != DrawPhase::None`) are silently dropped without dirtying the window or waking
 * the platform display link. Any layout measurement that needs another frame must call
 * `crate::motion::redraw_next_frame(window)` (which uses `window.on_next_frame`).
 */
import assert from "node:assert/strict";
import { describe, it } from "node:test";
import { appSources, readAppCode, rustFunctions, rustTokens, type RustToken } from "./rust-source.ts";

const PREPAINT_METHODS = new Set(["on_prepaint", "on_children_prepainted"]);
const DROPPED_CALLS = new Set(["refresh", "notify"]);
const DEFERRED_CALLS = new Set(["on_next_frame", "defer"]);

type Unit = { file: string; text: string; code: string };
type FnEntry = { file: string; text: string; name: string; body: RustToken[]; traitImpl: boolean; free: boolean };

function lineAt(text: string, at: number): number {
	let line = 1;
	for (let i = 0; i < at && i < text.length; i++) {
		if (text.charCodeAt(i) === 10) line++;
	}
	return line;
}

/** End index of the balanced `(...)` starting at `open`, or `-1`. */
function closeParen(tokens: RustToken[], open: number): number {
	let depth = 0;
	for (let i = open; i < tokens.length; i++) {
		const t = tokens[i]!.text;
		if (t === "(") depth++;
		else if (t === ")") {
			depth--;
			if (depth === 0) return i;
		}
	}
	return -1;
}

/** First argument token slice of a call whose `(` is at `open`, respecting closure `|...|` pipes. */
function firstArgSlice(tokens: RustToken[], open: number): RustToken[] {
	const end = closeParen(tokens, open);
	if (end === -1) return [];
	let depth = 0;
	let inPipes = false;
	for (let i = open + 1; i < end; i++) {
		const t = tokens[i]!.text;
		if (t === "(" || t === "[" || t === "{") depth++;
		else if (t === ")" || t === "]" || t === "}") depth--;
		else if (depth === 0 && t === "|") inPipes = !inPipes;
		else if (depth === 0 && !inPipes && t === ",") return tokens.slice(open + 1, i);
	}
	return tokens.slice(open + 1, end);
}

/** Direct `.refresh(` / `.notify(` calls in `slice`, skipping nested `on_next_frame`/`defer` closures. */
function droppedInSlice(file: string, text: string, slice: RustToken[], origin: string): string[] {
	const found: string[] = [];
	for (let i = 0; i < slice.length; i++) {
		if (slice[i]?.text !== ".") continue;
		const name = slice[i + 1]?.text ?? "";
		if (slice[i + 2]?.text !== "(") continue;
		if (DEFERRED_CALLS.has(name)) {
			const end = closeParen(slice, i + 2);
			if (end !== -1) i = end;
			continue;
		}
		if (DROPPED_CALLS.has(name)) {
			found.push(`${file}:${lineAt(text, slice[i + 1]!.at)}: .${name}( inside ${origin}`);
		}
	}
	return found;
}

/** Free-function calls (not `.method(` and not `Type::method(`) invoked inside `slice`. */
function helperCalls(slice: RustToken[]): string[] {
	const names: string[] = [];
	for (let i = 0; i < slice.length; i++) {
		const name = slice[i]!.text;
		if (!/^[a-z_]\w*$/.test(name) || slice[i + 1]?.text !== "(") continue;
		const prev = slice[i - 1]?.text;
		if (prev === "." || prev === "fn") continue;
		// Skip `Type::func(` (`rustTokens` emits two separate `":"` tokens for `"::"`).
		if (prev === ":" && slice[i - 2]?.text === ":" && /^[A-Z]/.test(slice[i - 3]?.text ?? "")) continue;
		names.push(name);
	}
	return names;
}

/** Finds dropped `.refresh(` or `.notify(` calls reachable from any prepaint entry point across `units`. */
function droppedPrepaintRedraws(units: Unit[]): string[] {
	const parsed = units.map((u) => {
		const tokens = rustTokens(u.text, u.code);
		const fns: FnEntry[] = rustFunctions(tokens).map((fn) => ({ file: u.file, text: u.text, ...fn }));
		const imported = new Set<string>();
		for (let i = 0; i < tokens.length; i++) {
			if (tokens[i]?.text !== "use") continue;
			for (let j = i + 1; j < tokens.length && tokens[j]?.text !== ";"; j++) {
				const t = tokens[j]!.text;
				if (/^[a-z_]\w*$/.test(t)) imported.add(t);
			}
		}
		return { ...u, tokens, fns, imported };
	});

	const freeFnsByName = new Map<string, FnEntry[]>();
	const importsByFile = new Map<string, Set<string>>();
	const prepaintFns: FnEntry[] = [];
	for (const u of parsed) {
		importsByFile.set(u.file, u.imported);
		for (const fn of u.fns) {
			if (fn.name === "prepaint" && fn.traitImpl) prepaintFns.push(fn);
			if (fn.free) {
				const list = freeFnsByName.get(fn.name) ?? [];
				list.push(fn);
				freeFnsByName.set(fn.name, list);
			}
		}
	}

	const hits: string[] = [];
	const seenHits = new Set<string>();
	const record = (list: string[]) => {
		for (const hit of list) {
			if (!seenHits.has(hit)) {
				seenHits.add(hit);
				hits.push(hit);
			}
		}
	};

	const walkHelpers = (startFile: string, calls: string[], origin: string) => {
		const visited = new Set<string>();
		const queue = calls.map((name) => ({ fromFile: startFile, name }));
		while (queue.length > 0) {
			const { fromFile, name } = queue.shift()!;
			const defs = freeFnsByName.get(name);
			if (!defs) continue;
			const local = defs.filter((d) => d.file === fromFile);
			const targets = local.length > 0 ? local : importsByFile.get(fromFile)?.has(name) ? defs : [];
			for (const def of targets) {
				const key = `${def.file}:${def.body[0]?.at ?? 0}`;
				if (visited.has(key)) continue;
				visited.add(key);
				record(droppedInSlice(def.file, def.text, def.body, `${origin} -> fn ${def.name}`));
				for (const nested of helperCalls(def.body)) queue.push({ fromFile: def.file, name: nested });
			}
		}
	};

	const inspect = (file: string, text: string, slice: RustToken[], origin: string) => {
		record(droppedInSlice(file, text, slice, origin));
		walkHelpers(file, helperCalls(slice), origin);
	};

	for (const u of parsed) {
		for (let i = 0; i < u.tokens.length; i++) {
			const tok = u.tokens[i]!.text;
			if (tok === "." && PREPAINT_METHODS.has(u.tokens[i + 1]?.text ?? "") && u.tokens[i + 2]?.text === "(") {
				const end = closeParen(u.tokens, i + 2);
				if (end !== -1) inspect(u.file, u.text, u.tokens.slice(i + 3, end), `.${u.tokens[i + 1]!.text}(`);
			} else if (tok === "canvas" && u.tokens[i + 1]?.text === "(" && u.tokens[i - 1]?.text !== "fn" && u.tokens[i - 1]?.text !== ".") {
				inspect(u.file, u.text, firstArgSlice(u.tokens, i + 1), "canvas(");
			}
		}
	}

	for (const def of prepaintFns) inspect(def.file, def.text, def.body, "fn prepaint");
	return hits;
}

describe("gpui prepaint redraw calls", () => {
	it("catches inline callbacks, canvas prepaint, fn prepaint, same-file and cross-file helpers, and ignores Type::func and safe wakeups", () => {
		const aText = [
			"use b::measure_rest;",
			"fn redraw_next_frame(window: &Window) { window.on_next_frame(|window, _| window.refresh()); }",
			"fn ok() { div().on_children_prepainted(|_, window, _| { let _ = ScrollOverflow::of(); redraw_next_frame(window); }); }",
			"fn of(cx: &mut App) { cx.notify(); }",
			"fn click() { div().on_click(|_, window, cx| { window.refresh(); cx.notify(); }); }",
			"fn inline_bad() {",
			"  div().on_prepaint(|_, window, _| { window.refresh(); });",
			"  div().on_children_prepainted(|_, _, cx| { cx.notify(); });",
			"  canvas(|_, window, _| { window.refresh(); }, |_, _, _, _| {});",
			"}",
			"impl El for X { fn prepaint(&mut self, window: &mut Window) { window.refresh(); } }",
			"fn local_call() { div().on_children_prepainted(|c, _, cx| outer_helper(c, cx)); }",
			"fn outer_helper(c: (), cx: &mut App) { inner_helper(cx); }",
			"fn inner_helper(cx: &mut App) { cx.notify(); }",
			"fn cross_call() { div().on_children_prepainted(measure_rest()); }",
			"#[cfg(test)] mod tests { fn t() { div().on_prepaint(|_, w, _| w.refresh()); } }",
		].join("\n");
		const bText = "pub(crate) fn measure_rest() -> impl Fn() { || cx.notify() }\n";
		const units = [
			{ file: "a.rs", text: aText, code: readAppCode(aText).code },
			{ file: "b.rs", text: bText, code: readAppCode(bText).code },
		];
		assert.deepEqual(droppedPrepaintRedraws(units), [
			"a.rs:7: .refresh( inside .on_prepaint(",
			"a.rs:8: .notify( inside .on_children_prepainted(",
			"a.rs:9: .refresh( inside canvas(",
			"a.rs:14: .notify( inside .on_children_prepainted( -> fn inner_helper",
			"b.rs:1: .notify( inside .on_children_prepainted( -> fn measure_rest",
			"a.rs:11: .refresh( inside fn prepaint",
		]);
	});

	it("never calls window.refresh() or cx.notify() during prepaint in crates/app", () => {
		const units = appSources().filter(({ file }) => file.startsWith("crates/app/src/")).map(({ file, text, code }) => ({ file, text, code }));
		const found = droppedPrepaintRedraws(units);
		assert.deepEqual(
			found,
			[],
			`Use crate::motion::redraw_next_frame(window) instead of window.refresh() or cx.notify() during prepaint:\n${found.join("\n")}`,
		);
	});
});
