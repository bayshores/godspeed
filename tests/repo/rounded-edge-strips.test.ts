/**
 * GPUI's `overflow_hidden()` clips child quads to the axis-aligned bounding box, not the rounded
 * corner arc. An edge-anchored child strip (`bottom_0()` / `top_0()` / `left_0()` / `right_0()`
 * painted with `.bg(...)`) directly inside a `.rounded(...)` container pokes square corners past
 * the rounded arc unless it is inset past the corner radius or carries a matching corner radius.
 */
import assert from "node:assert/strict";
import { describe, it } from "node:test";
import { appSources, readAppCode, rustFunctions, rustTokens, type RustToken } from "./rust-source.ts";

const ROUND_METHODS = new Set([
	"rounded",
	"rounded_full",
	"rounded_t",
	"rounded_b",
	"rounded_l",
	"rounded_r",
	"rounded_tl",
	"rounded_tr",
	"rounded_bl",
	"rounded_br",
]);

const EDGE_ZERO_METHODS = new Set(["top_0", "bottom_0", "left_0", "right_0"]);
const CHILD_METHODS = new Set(["child", "children"]);

type Unit = { file: string; text: string; code: string };

function matchingGroupEnd(tokens: RustToken[], open: number, openTok: string, closeTok: string): number {
	let depth = 0;
	for (let i = open; i < tokens.length; i++) {
		const t = tokens[i]!.text;
		if (t === openTok) depth++;
		else if (t === closeTok) {
			depth--;
			if (depth === 0) return i;
		}
	}
	return -1;
}

function lineNumberAt(text: string, offset: number): number {
	return text.slice(0, offset).split("\n").length;
}

/** Whether a `.rounded(...)` argument is an explicit zero radius (`px(0.)` / `0`). */
function isZeroRadiusArg(arg: RustToken[]): boolean {
	const raw = arg.map((t) => t.text).join("");
	return raw === "px(0.)" || raw === "px(0.0)" || raw === "px(0)" || raw === "0." || raw === "0";
}

type MethodCall = { name: string; at: number; arg: RustToken[]; next: number };

/** Reads consecutive `.method(...)` calls starting from `start` at brace/paren depth 0. */
function readChainCalls(tokens: RustToken[], start: number): { calls: MethodCall[]; end: number } {
	const calls: MethodCall[] = [];
	let i = start;
	while (i < tokens.length) {
		const t = tokens[i]!.text;
		if (t === "." && tokens[i + 2]?.text === "(") {
			const end = matchingGroupEnd(tokens, i + 2, "(", ")");
			if (end === -1) break;
			calls.push({ name: tokens[i + 1]!.text, at: tokens[i + 1]!.at, arg: tokens.slice(i + 3, end), next: end + 1 });
			i = end + 1;
			continue;
		}
		if (t === "(" || t === "[" || t === "{") {
			const close = t === "(" ? ")" : t === "[" ? "]" : "}";
			const end = matchingGroupEnd(tokens, i, t, close);
			if (end === -1) break;
			i = end + 1;
			continue;
		}
		if (t === ";" || t === "," || t === ")" || t === "]" || t === "}") break;
		i++;
	}
	return { calls, end: i };
}

/** Collects `let name = expr;` RHS slices in one function body. */
function localBindings(body: RustToken[]): Map<string, RustToken[]> {
	const map = new Map<string, RustToken[]>();
	let depth = 0;
	for (let i = 0; i < body.length; i++) {
		const t = body[i]!.text;
		if (t === "(" || t === "[" || t === "{") depth++;
		else if (t === ")" || t === "]" || t === "}") depth = Math.max(0, depth - 1);
		if (t !== "let") continue;
		const nameIdx = body[i + 1]?.text === "mut" ? i + 2 : i + 1;
		const name = body[nameIdx]?.text ?? "";
		if (!/^[a-z_]\w*$/.test(name)) continue;
		let eq = nameIdx + 1;
		while (eq < body.length && body[eq]!.text !== "=" && body[eq]!.text !== ";") eq++;
		if (body[eq]?.text !== "=") continue;
		let end = eq + 1;
		let d = 0;
		while (end < body.length) {
			const tok = body[end]!.text;
			if (tok === "(" || tok === "[" || tok === "{") d++;
			else if (tok === ")" || tok === "]" || tok === "}") {
				if (d === 0) break;
				d--;
			} else if (tok === ";" && d === 0) break;
			end++;
		}
		if (depth >= 0) map.set(name, body.slice(eq + 1, end));
	}
	return map;
}

/**
 * Checks whether any builder expression in `expr` paints a `.bg(...)` strip flush against two
 * meeting edges (touching a corner: e.g. `bottom_0` + `left_0` or `right_0`, `top_0` + `left_0` or
 * `right_0`) without a rounding call on that same builder chain.
 */
function unroundedStripAt(expr: RustToken[]): number | null {
	for (let i = 0; i < expr.length; i++) {
		const tok = expr[i]!.text;
		if (tok !== "div" && tok !== "h_flex" && tok !== "v_flex") continue;
		if (expr[i + 1]?.text !== "(" || expr[i + 2]?.text !== ")") continue;
		const { calls } = readChainCalls(expr, i + 3);
		let hasBg = false;
		let hasRound = false;
		const edges = new Set<string>();
		let edgeAt = expr[i]!.at;
		for (const call of calls) {
			if (call.name === "bg") hasBg = true;
			if (ROUND_METHODS.has(call.name) && !isZeroRadiusArg(call.arg)) hasRound = true;
			if (EDGE_ZERO_METHODS.has(call.name)) {
				if (edges.size === 0) edgeAt = call.at;
				edges.add(call.name);
			}
		}
		const hitsVertical = edges.has("top_0") || edges.has("bottom_0");
		const hitsHorizontal = edges.has("left_0") || edges.has("right_0");
		if (hasBg && !hasRound && hitsVertical && hitsHorizontal) return edgeAt;
	}
	return null;
}

/** Finds every unrounded corner-touching edge strip placed directly inside a `.rounded(...)` container. */
function findUnroundedEdgeStrips(units: Unit[]): string[] {
	const hits: string[] = [];
	for (const unit of units) {
		const tokens = rustTokens(unit.text, unit.code);
		for (const fn of rustFunctions(tokens)) {
			const bindings = localBindings(fn.body);
			for (let i = 0; i < fn.body.length; i++) {
				const tok = fn.body[i]!.text;
				if (tok !== "div" && tok !== "h_flex" && tok !== "v_flex") continue;
				if (fn.body[i + 1]?.text !== "(" || fn.body[i + 2]?.text !== ")") continue;
				const { calls } = readChainCalls(fn.body, i + 3);
				const isRounded = calls.some((c) => ROUND_METHODS.has(c.name) && !isZeroRadiusArg(c.arg));
				if (!isRounded) continue;
				for (const call of calls) {
					if (!CHILD_METHODS.has(call.name)) continue;
					let hitAt = unroundedStripAt(call.arg);
					if (hitAt === null && call.arg.length === 1 && /^[a-z_]\w*$/.test(call.arg[0]!.text)) {
						const rhs = bindings.get(call.arg[0]!.text);
						if (rhs) hitAt = unroundedStripAt(rhs);
					}
					if (hitAt !== null) {
						hits.push(`${unit.file}:${lineNumberAt(unit.text, hitAt)}: unrounded edge strip inside .rounded(...) container`);
					}
				}
			}
		}
	}
	return hits;
}

describe("unrounded edge strips inside rounded containers", () => {
	it("catches inline and local-variable unrounded edge strips while allowing inset, rounded, and unrounded-parent strips", () => {
		const sample = [
			"fn bad_inline(c: Hsla) {",
			"  div().rounded(px(8.)).overflow_hidden().child(div().absolute().left_0().right_0().bottom_0().h(px(2.)).bg(c));",
			"}",
			"fn bad_local(accent: Option<Hsla>) {",
			"  let strip = accent.map(|c| div().absolute().left_0().right_0().bottom_0().h(px(2.)).bg(c));",
			"  div().rounded(px(8.)).children(strip);",
			"}",
			"fn bad_corner(c: Hsla) {",
			"  div().rounded(px(6.)).child(div().absolute().top_0().left_0().w(px(6.)).bg(c));",
			"}",
			"fn ok_inset(accent: Option<Hsla>) {",
			"  let strip = accent.map(|c| div().absolute().left(px(8.)).right(px(8.)).bottom_0().h(px(2.)).bg(c));",
			"  div().rounded(px(8.)).children(strip);",
			"}",
			"fn ok_rounded_child(c: Hsla) {",
			"  div().rounded(px(8.)).child(div().absolute().left_0().right_0().bottom_0().h(px(2.)).rounded_b(px(8.)).bg(c));",
			"}",
			"fn ok_square_parent(c: Hsla) {",
			"  div().relative().child(div().absolute().left_0().right_0().bottom_0().h(px(2.)).bg(c));",
			"}",
			"fn ok_transparent_hit_box() {",
			"  div().rounded(px(8.)).child(div().absolute().top_0().left_0().right_0().h(px(12.)));",
			"}",
		].join("\n");
		const hits = findUnroundedEdgeStrips([{ file: "sample.rs", text: sample, code: readAppCode(sample).code }]);
		assert.deepEqual(hits, [
			"sample.rs:2: unrounded edge strip inside .rounded(...) container",
			"sample.rs:5: unrounded edge strip inside .rounded(...) container",
			"sample.rs:9: unrounded edge strip inside .rounded(...) container",
		]);
	});

	it("finds no unrounded edge strips inside rounded containers in crates/app", () => {
		const units = appSources()
			.filter(({ file }) => file.startsWith("crates/app/src/"))
			.map(({ file, text, code }) => ({ file, text, code }));
		const hits = findUnroundedEdgeStrips(units);
		assert.deepEqual(
			hits,
			[],
			`Inset edge strips past the container corner radius or add matching corner radii so GPUI's box-clip does not leak square corners:\n${hits.join("\n")}`,
		);
	});
});
