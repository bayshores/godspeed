/**
 * Inside GPUI prepaint (`Element::prepaint`, `.on_prepaint(...)`, and `.on_children_prepainted(...)`),
 * the window is in `DrawPhase::Prepaint`: both `window.refresh()` (`not_drawing()` is false) and
 * `cx.notify()` (`draw_phase != DrawPhase::None`) are silently dropped without dirtying the window
 * or waking the platform display link. Any layout measurement that needs another frame must call
 * `crate::motion::redraw_next_frame(window)` (which uses `window.on_next_frame`).
 */
import assert from "node:assert/strict";
import { describe, it } from "node:test";
import { appSources, readAppCode, rustTokens, type RustToken } from "./rust-source.ts";

const PREPAINT_METHODS = new Set(["on_prepaint", "on_children_prepainted"]);
const DROPPED_CALLS = new Set(["refresh", "notify"]);
const DEFERRED_CALLS = new Set(["on_next_frame", "defer"]);

type FnDef = { file: string; name: string; isMethod: boolean; text: string; tokens: RustToken[]; bodyStart: number; bodyEnd: number };

function lineAt(text: string, at: number): number {
	let line = 1;
	for (let i = 0; i < at && i < text.length; i++) {
		if (text.charCodeAt(i) === 10) line++;
	}
	return line;
}

function closeDelim(tokens: RustToken[], openIdx: number, open: string, close: string): number {
	let depth = 0;
	for (let i = openIdx; i < tokens.length; i++) {
		const t = tokens[i]!.text;
		if (t === open) depth++;
		else if (t === close && --depth === 0) return i;
	}
	return -1;
}

/** Extracts `fn name(...) { ... }` spans from `tokens`, tracking whether they sit inside an `impl` block. */
function collectFns(file: string, text: string, tokens: RustToken[]): FnDef[] {
	const defs: FnDef[] = [];
	const implEnds: number[] = [];
	for (let i = 0; i < tokens.length; i++) {
		while (implEnds.length > 0 && i > implEnds[implEnds.length - 1]!) implEnds.pop();
		if (tokens[i]?.text === "impl") {
			let b = i + 1;
			while (b < tokens.length && tokens[b]?.text !== "{" && tokens[b]?.text !== ";") b++;
			if (tokens[b]?.text === "{") {
				const end = closeDelim(tokens, b, "{", "}");
				if (end !== -1) implEnds.push(end);
			}
			continue;
		}
		if (tokens[i]?.text !== "fn") continue;
		const name = tokens[i + 1]?.text;
		if (!name || !/^[A-Za-z_]\w*$/.test(name)) continue;
		let j = i + 2;
		while (j < tokens.length && tokens[j]?.text !== "(" && tokens[j]?.text !== "{" && tokens[j]?.text !== ";") j++;
		if (tokens[j]?.text !== "(") continue;
		const closeP = closeDelim(tokens, j, "(", ")");
		if (closeP === -1) continue;
		let k = closeP + 1;
		while (k < tokens.length && tokens[k]?.text !== "{" && tokens[k]?.text !== ";") k++;
		if (tokens[k]?.text !== "{") continue;
		const bodyEnd = closeDelim(tokens, k, "{", "}");
		if (bodyEnd === -1) continue;
		defs.push({ file, name, isMethod: implEnds.length > 0, text, tokens, bodyStart: k, bodyEnd });
	}
	return defs;
}

/** Finds free-function calls `helper(` or `mod::helper(` inside `[from, to]`, skipping deferred callbacks. */
function helperCalls(tokens: RustToken[], from: number, to: number): string[] {
	const names: string[] = [];
	for (let i = from; i <= to; i++) {
		if (tokens[i]?.text === "." && DEFERRED_CALLS.has(tokens[i + 1]?.text ?? "") && tokens[i + 2]?.text === "(") {
			const end = closeDelim(tokens, i + 2, "(", ")");
			if (end !== -1) {
				i = end;
				continue;
			}
		}
		const tok = tokens[i]?.text ?? "";
		if (!/^[a-z_]\w*$/.test(tok)) continue;
		if (tokens[i + 1]?.text !== "(") continue;
		const prev = tokens[i - 1]?.text;
		if (prev === ".") continue;
		if (prev === "::") {
			const qualifier = tokens[i - 2]?.text ?? "";
			if (/^[A-Z]/.test(qualifier)) continue;
		}
		names.push(tok);
	}
	return names;
}

/** Finds `.refresh(` or `.notify(` calls directly inside `[from, to]`, skipping `on_next_frame(...)` / `defer(...)`. */
function droppedInSpan(file: string, text: string, tokens: RustToken[], from: number, to: number, origin: string): string[] {
	const hits: string[] = [];
	for (let i = from; i <= to; i++) {
		if (tokens[i]?.text !== ".") continue;
		const next = tokens[i + 1];
		if (!next || tokens[i + 2]?.text !== "(") continue;
		if (DEFERRED_CALLS.has(next.text)) {
			const end = closeDelim(tokens, i + 2, "(", ")");
			if (end !== -1) {
				i = end;
				continue;
			}
		}
		if (DROPPED_CALLS.has(next.text)) {
			hits.push(`${file}:${lineAt(text, next.at)}: .${next.text}( inside ${origin}`);
		}
	}
	return hits;
}

/** Checks a set of `(file, text, code)` units for dropped redraws in prepaint callbacks, `fn prepaint`, and helpers they call. */
function droppedPrepaintRedraws(units: Array<{ file: string; text: string; code: string }>): string[] {
	const parsed = units.map((u) => ({ ...u, tokens: rustTokens(u.text, u.code) }));
	const freeFnsByName = new Map<string, FnDef[]>();
	const prepaintFns: FnDef[] = [];
	for (const u of parsed) {
		for (const def of collectFns(u.file, u.text, u.tokens)) {
			if (def.name === "prepaint") prepaintFns.push(def);
			if (!def.isMethod) {
				const list = freeFnsByName.get(def.name) ?? [];
				list.push(def);
				freeFnsByName.set(def.name, list);
			}
		}
	}

	const hits: string[] = [];
	const seen = new Set<string>();
	const record = (items: string[]) => {
		for (const item of items) {
			if (!seen.has(item)) {
				seen.add(item);
				hits.push(item);
			}
		}
	};

	const importsByFile = new Map<string, Set<string>>();
	for (const u of parsed) {
		const imported = new Set<string>();
		for (let i = 0; i < u.tokens.length; i++) {
			if (u.tokens[i]?.text !== "use") continue;
			for (let j = i + 1; j < u.tokens.length && u.tokens[j]?.text !== ";"; j++) {
				const t = u.tokens[j]!.text;
				if (/^[a-z_]\w*$/.test(t)) imported.add(t);
			}
		}
		importsByFile.set(u.file, imported);
	}

	const walkHelpers = (startFile: string, calls: string[], origin: string, visited: Set<string>) => {
		const queue: Array<{ fromFile: string; name: string }> = calls.map((name) => ({ fromFile: startFile, name }));
		while (queue.length > 0) {
			const { fromFile, name } = queue.shift()!;
			const defs = freeFnsByName.get(name);
			if (!defs) continue;
			const local = defs.filter((d) => d.file === fromFile);
			const targets = local.length > 0 ? local : importsByFile.get(fromFile)?.has(name) ? defs : [];
			for (const def of targets) {
				const key = `${def.file}:${def.bodyStart}`;
				if (visited.has(key)) continue;
				visited.add(key);
				record(droppedInSpan(def.file, def.text, def.tokens, def.bodyStart, def.bodyEnd, `${origin} -> fn ${def.name}`));
				for (const nested of helperCalls(def.tokens, def.bodyStart, def.bodyEnd)) {
					queue.push({ fromFile: def.file, name: nested });
				}
			}
		}
	};

	for (const u of parsed) {
		for (let i = 0; i < u.tokens.length; i++) {
			if (u.tokens[i]?.text !== ".") continue;
			const method = u.tokens[i + 1]?.text ?? "";
			if (!PREPAINT_METHODS.has(method) || u.tokens[i + 2]?.text !== "(") continue;
			const end = closeDelim(u.tokens, i + 2, "(", ")");
			if (end === -1) continue;
			const origin = `.${method}(`;
			record(droppedInSpan(u.file, u.text, u.tokens, i + 2, end, origin));
			walkHelpers(u.file, helperCalls(u.tokens, i + 2, end), origin, new Set());
		}
	}

	for (const def of prepaintFns) {
		record(droppedInSpan(def.file, def.text, def.tokens, def.bodyStart, def.bodyEnd, "fn prepaint"));
		walkHelpers(def.file, helperCalls(def.tokens, def.bodyStart, def.bodyEnd), "fn prepaint", new Set());
	}

	return hits;
}

describe("gpui prepaint redraw calls", () => {
	it("catches inline prepaint callbacks, fn prepaint, same-file and cross-file helpers, and ignores safe wakeups", () => {
		const aText = [
			"use b::measure_rest;",
			"fn redraw_next_frame(window: &Window) { window.on_next_frame(|window, _| window.refresh()); }",
			"fn ok() { div().on_children_prepainted(|_, window, _| { redraw_next_frame(window); }); }",
			"fn click() { div().on_click(|_, window, cx| { window.refresh(); cx.notify(); }); }",
			"fn inline_bad() {",
			"  div().on_prepaint(|_, window, _| { window.refresh(); });",
			"  div().on_children_prepainted(|_, _, cx| { cx.notify(); });",
			"}",
			"impl El for X { fn prepaint(&mut self, window: &mut Window) { window.refresh(); } }",
			"fn local_call() { div().on_children_prepainted(|c, _, cx| outer_helper(c, cx)); }",
			"fn outer_helper(c: (), cx: &mut App) { inner_helper(cx); }",
			"fn inner_helper(cx: &mut App) { cx.notify(); }",
			"fn cross_call() { div().on_children_prepainted(measure_rest()); }",
			"#[cfg(test)] mod tests { fn t() { div().on_prepaint(|_, w, _| w.refresh()); } }",
		].join("\n");
		const bText = "pub(crate) fn measure_rest() { cx.notify(); }\n";
		const units = [
			{ file: "a.rs", text: aText, code: readAppCode(aText).code },
			{ file: "b.rs", text: bText, code: readAppCode(bText).code },
		];
		assert.deepEqual(droppedPrepaintRedraws(units), [
			"a.rs:6: .refresh( inside .on_prepaint(",
			"a.rs:7: .notify( inside .on_children_prepainted(",
			"a.rs:12: .notify( inside .on_children_prepainted( -> fn inner_helper",
			"b.rs:1: .notify( inside .on_children_prepainted( -> fn measure_rest",
			"a.rs:9: .refresh( inside fn prepaint",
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
