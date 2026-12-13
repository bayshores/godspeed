/**
 * Guards the rule in `docs/ui-rules.md`: every red word on glass takes `tokens.error_ink()`, never
 * raw `tokens.status.wrong`. Words that sit on their own red wash (`tokens.status.wrong_wash`) keep
 * `tokens.status.wrong`.
 */
import assert from "node:assert/strict";
import { describe, it } from "node:test";
import { appSources, readAppCode, rustFunctions, type RustToken, rustTokens } from "./rust-source.ts";

function lineNumberAt(text: string, offset: number): number {
	return text.slice(0, offset).split("\n").length;
}

function hasStatusField(slice: readonly RustToken[], field: string): boolean {
	for (let i = 0; i + 3 < slice.length; i += 1) {
		if (slice[i]!.text === "." && slice[i + 1]!.text === "status" && slice[i + 2]!.text === "." && slice[i + 3]!.text === field) {
			return true;
		}
	}
	return false;
}

/** Checks for `.status.<field>` at brace depth 0 (outside nested `{ ... }` blocks). */
function hasStatusFieldOutsideBraces(slice: readonly RustToken[], field: string): boolean {
	let braceDepth = 0;
	for (let i = 0; i < slice.length; i += 1) {
		const t = slice[i]!.text;
		if (t === "{") braceDepth += 1;
		else if (t === "}") braceDepth = Math.max(0, braceDepth - 1);
		else if (braceDepth === 0 && i + 3 < slice.length && t === "." && slice[i + 1]!.text === "status" && slice[i + 2]!.text === "." && slice[i + 3]!.text === field) {
			return true;
		}
	}
	return false;
}

function referencesAny(slice: readonly RustToken[], names: ReadonlySet<string>): boolean {
	for (let i = 0; i < slice.length; i += 1) {
		const prev = slice[i - 1]?.text ?? "";
		const next = slice[i + 1]?.text ?? "";
		if (prev !== "." && prev !== ":" && next !== ":" && next !== "(" && names.has(slice[i]!.text)) {
			return true;
		}
	}
	return false;
}

/** If `slice` is wrapped in a single matching pair of `open`/`close`, returns the inner tokens. */
function unwrapBalanced(slice: readonly RustToken[], open: string, close: string): readonly RustToken[] | null {
	if (slice.length < 2 || slice[0]!.text !== open || slice[slice.length - 1]!.text !== close) return null;
	let depth = 0;
	for (let i = 0; i < slice.length; i += 1) {
		const t = slice[i]!.text;
		if (t === open) depth += 1;
		else if (t === close) {
			depth -= 1;
			if (depth === 0) return i === slice.length - 1 ? slice.slice(1, -1) : null;
		}
	}
	return null;
}

/** Splits `slice` at top-level occurrences of `sep` (outside `()`, `[]`, `{}`). */
function splitTopLevel(slice: readonly RustToken[], sep: string): readonly (readonly RustToken[])[] {
	const parts: RustToken[][] = [];
	let start = 0;
	let depth = 0;
	for (let i = 0; i < slice.length; i += 1) {
		const t = slice[i]!.text;
		if (t === "(" || t === "[" || t === "{") depth += 1;
		else if (t === ")" || t === "]" || t === "}") depth = Math.max(0, depth - 1);
		else if (t === sep && depth === 0) {
			parts.push(slice.slice(start, i));
			start = i + 1;
		}
	}
	const tail = slice.slice(start);
	if (tail.length > 0) parts.push(tail);
	return parts;
}

/** Whether `inner` has a top-level `=>` (i.e. it is a `match` body). */
function hasTopLevelArrow(inner: readonly RustToken[]): boolean {
	let depth = 0;
	for (let i = 0; i + 1 < inner.length; i += 1) {
		const t = inner[i]!.text;
		if (t === "(" || t === "[" || t === "{") depth += 1;
		else if (t === ")" || t === "]" || t === "}") depth = Math.max(0, depth - 1);
		else if (depth === 0 && t === "=" && inner[i + 1]!.text === ">") return true;
	}
	return false;
}

/** Splits a `match` body into the expression slice after `=>` for each arm. */
function splitMatchArmBodies(inner: readonly RustToken[]): readonly (readonly RustToken[])[] {
	const arms: RustToken[][] = [];
	let start = 0;
	let depth = 0;
	let seenArrow = false;
	for (let i = 0; i < inner.length; i += 1) {
		const t = inner[i]!.text;
		if (t === "(" || t === "[" || t === "{") {
			depth += 1;
		} else if (t === ")" || t === "]" || t === "}") {
			depth = Math.max(0, depth - 1);
			if (t === "}" && depth === 0 && seenArrow) {
				const next = inner[i + 1]?.text ?? "";
				if (next !== "," && next !== "." && next !== "?" && next !== ";") {
					arms.push(inner.slice(start, i + 1));
					start = i + 1;
					seenArrow = false;
				}
			}
		} else if (depth === 0 && t === "=" && inner[i + 1]?.text === ">") {
			seenArrow = true;
			i += 1;
		} else if (depth === 0 && t === "," && seenArrow) {
			arms.push(inner.slice(start, i));
			start = i + 1;
			seenArrow = false;
		}
	}
	if (start < inner.length) arms.push(inner.slice(start));

	const bodies: RustToken[][] = [];
	for (const arm of arms) {
		let d = 0;
		for (let i = 0; i + 1 < arm.length; i += 1) {
			const t = arm[i]!.text;
			if (t === "(" || t === "[" || t === "{") d += 1;
			else if (t === ")" || t === "]" || t === "}") d = Math.max(0, d - 1);
			else if (d === 0 && t === "=" && arm[i + 1]!.text === ">") {
				bodies.push(arm.slice(i + 2));
				break;
			}
		}
	}
	return bodies;
}

/** Bound variable names inside a `let` pattern (simple identifier or nested tuple). */
function patternIdentifiers(pat: readonly RustToken[]): string[] {
	const names: string[] = [];
	for (let i = 0; i < pat.length; i += 1) {
		const text = pat[i]!.text;
		if (text === "mut" || text === "ref" || text === "_" || !/^[A-Za-z_]\w*$/.test(text)) continue;
		const prev = pat[i - 1]?.text ?? "";
		const next = pat[i + 1]?.text ?? "";
		if (prev === ":" || prev === "." || next === ":") continue;
		names.push(text);
	}
	return names;
}

/** Returns each independent branch of a `match` or `if`/`else` RHS, or `[rhs]` otherwise. */
function rhsBranches(rhs: readonly RustToken[]): readonly (readonly RustToken[])[] {
	const first = rhs[0]?.text;
	if (first === "match") {
		let depth = 0;
		for (let i = 1; i < rhs.length; i += 1) {
			const t = rhs[i]!.text;
			if (t === "(" || t === "[") depth += 1;
			else if (t === ")" || t === "]") depth = Math.max(0, depth - 1);
			else if (t === "{" && depth === 0) {
				let end = i + 1;
				let b = 1;
				for (; end < rhs.length && b > 0; end += 1) {
					if (rhs[end]!.text === "{") b += 1;
					else if (rhs[end]!.text === "}") b -= 1;
				}
				const inner = rhs.slice(i + 1, b === 0 ? end - 1 : end);
				if (hasTopLevelArrow(inner)) return splitMatchArmBodies(inner);
				i = end - 1;
			}
		}
	}
	if (first === "if") {
		const branches: RustToken[][] = [];
		let depth = 0;
		for (let i = 1; i < rhs.length; i += 1) {
			const t = rhs[i]!.text;
			if (t === "(" || t === "[") depth += 1;
			else if (t === ")" || t === "]") depth = Math.max(0, depth - 1);
			else if (t === "{" && depth === 0) {
				let end = i + 1;
				let b = 1;
				for (; end < rhs.length && b > 0; end += 1) {
					if (rhs[end]!.text === "{") b += 1;
					else if (rhs[end]!.text === "}") b -= 1;
				}
				branches.push(rhs.slice(i, end));
				i = end - 1;
			}
		}
		if (branches.length > 0) return branches;
	}
	return [rhs];
}

/** Trailing expression of a block `{ ... }` (or `slice` itself if not a block). */
function trailingExpr(slice: readonly RustToken[]): readonly RustToken[] {
	const inner = unwrapBalanced(slice, "{", "}");
	if (!inner) return slice;
	const stmts = splitTopLevel(inner, ";");
	return stmts[stmts.length - 1] ?? inner;
}

/** Marks bound names in `pat` whose corresponding RHS expression uses raw `status.wrong` without `wrong_wash`. */
function collectTainted(pat: readonly RustToken[], rhs: readonly RustToken[], rawWrong: ReadonlySet<string>, tainted: Set<string>): void {
	for (const branch of rhsBranches(rhs)) {
		if (hasStatusField(branch, "wrong_wash")) continue;
		const patInner = unwrapBalanced(pat, "(", ")");
		if (patInner) {
			const patItems = splitTopLevel(patInner, ",");
			const rhsInner = unwrapBalanced(trailingExpr(branch), "(", ")");
			const rhsItems = rhsInner ? splitTopLevel(rhsInner, ",") : null;
			if (rhsItems && rhsItems.length === patItems.length) {
				for (let i = 0; i < patItems.length; i += 1) {
					collectTainted(patItems[i]!, rhsItems[i]!, rawWrong, tainted);
				}
				continue;
			}
		}
		if (hasStatusField(branch, "wrong") || referencesAny(branch, rawWrong)) {
			for (const name of patternIdentifiers(pat)) tainted.add(name);
		}
	}
}

function recordRawWrongLet(stmt: readonly RustToken[], rawWrong: Set<string>): void {
	if (stmt[0]?.text !== "let") return;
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
	if (eq < 2 || eq + 1 >= stmt.length) return;
	const lhs = stmt.slice(1, eq);
	let typeColon = -1;
	depth = 0;
	for (let i = 0; i < lhs.length; i += 1) {
		const t = lhs[i]!.text;
		if (t === "(" || t === "[" || t === "{") depth += 1;
		else if (t === ")" || t === "]" || t === "}") depth -= 1;
		else if (t === ":" && depth === 0 && lhs[i - 1]?.text !== ":" && lhs[i + 1]?.text !== ":") {
			typeColon = i;
			break;
		}
	}
	const pat = typeColon >= 0 ? lhs.slice(0, typeColon) : lhs;
	const names = patternIdentifiers(pat);
	if (names.length === 0) return;
	const rhs = stmt.slice(eq + 1);
	const tainted = new Set<string>();
	collectTainted(pat, rhs, rawWrong, tainted);
	for (const name of names) rawWrong.delete(name);
	for (const name of tainted) rawWrong.add(name);
}

/** Lines where `Words::new(...)` uses raw `status.wrong` without `status.wrong_wash` in the same statement or arm. */
function rawWrongWordsLines(text: string, code = readAppCode(text).code): number[] {
	const tokens = rustTokens(text, code);
	const lines = new Set<number>();

	const walkUnit = (unit: readonly RustToken[], rawWrong: Set<string>, inheritedWash: boolean) => {
		if (unit.length === 0) return;
		const hasWash = inheritedWash || hasStatusFieldOutsideBraces(unit, "wrong_wash");

		// Check `Words::new(...)` calls at brace depth 0 and recurse into nested `{ ... }` blocks.
		let braceDepth = 0;
		for (let i = 0; i < unit.length; i += 1) {
			const t = unit[i]!.text;
			if (t === "{") {
				if (braceDepth === 0) {
					let end = i + 1;
					let b = 1;
					for (; end < unit.length && b > 0; end += 1) {
						if (unit[end]!.text === "{") b += 1;
						else if (unit[end]!.text === "}") b -= 1;
					}
					walkBlock(unit.slice(i + 1, b === 0 ? end - 1 : end), new Set(rawWrong), hasWash);
					i = end - 1;
					continue;
				}
				braceDepth += 1;
			} else if (t === "}") {
				braceDepth = Math.max(0, braceDepth - 1);
			} else if (
				braceDepth === 0 &&
				i + 4 < unit.length &&
				t === "Words" &&
				unit[i + 1]!.text === ":" &&
				unit[i + 2]!.text === ":" &&
				unit[i + 3]!.text === "new" &&
				unit[i + 4]!.text === "("
			) {
				let depth = 1;
				let end = i + 5;
				for (; end < unit.length && depth > 0; end += 1) {
					if (unit[end]!.text === "(") depth += 1;
					else if (unit[end]!.text === ")") depth -= 1;
				}
				const args = unit.slice(i + 5, depth === 0 ? end - 1 : end);
				if (!hasWash && (hasStatusField(args, "wrong") || referencesAny(args, rawWrong))) {
					lines.add(lineNumberAt(text, unit[i]!.at));
				}
			}
		}

		recordRawWrongLet(unit, rawWrong);
	};

	const walkBlock = (inner: readonly RustToken[], rawWrong: Set<string>, inheritedWash: boolean) => {
		if (hasTopLevelArrow(inner)) {
			for (const armBody of splitMatchArmBodies(inner)) {
				walkUnit(armBody, new Set(rawWrong), inheritedWash);
			}
			return;
		}
		for (const stmt of splitTopLevel(inner, ";")) {
			walkUnit(stmt, rawWrong, inheritedWash);
		}
	};

	for (const fn of rustFunctions(tokens)) {
		const inner = unwrapBalanced(fn.body, "{", "}") ?? fn.body;
		walkBlock(inner, new Set<string>(), false);
	}

	return [...lines].sort((a, b) => a - b);
}

describe("red words on glass use tokens.error_ink()", () => {
	it("catches Words::new with status.wrong directly, via locals/tuples, or inside nested blocks and arms, and allows words on status.wrong_wash", () => {
		const sample = [
			'fn direct() { let _ = Words::new("Error", Role::Ui, tokens.status.wrong); }',
			'fn via_local() { let red = tokens.status.wrong; let _ = Words::new("Error", Role::Ui, red); }',
			'fn conditional(ok: bool) { let ink = if ok { tokens.status.right } else { tokens.status.wrong }; let _ = Words::new("Bad", Role::Ui, ink); }',
			'fn bad_tuple() { let (glass, fg) = (tokens.glass.tile, tokens.status.wrong); let _ = Words::new("Bad", Role::Ui, fg); }',
			'fn bad_tuple_match(bad: bool) { let (glass, fg) = match bad { true => (tokens.glass.tile, tokens.status.wrong), false => (tokens.glass.tile, tokens.text.one) }; let _ = Words::new("Bad", Role::Ui, fg); }',
			'fn bad_tuple_mixed_arms(washed: bool) { let (bg, fg) = match washed { true => (tokens.status.wrong_wash, tokens.status.wrong), false => (tokens.glass.tile, tokens.status.wrong) }; let _ = div().bg(bg).child(Words::new("Bad", Role::Ui, fg)); }',
			'fn nested_if_let(bad: bool) { if bad { let ink = tokens.status.wrong; let _ = Words::new("Bad", Role::Ui, ink); } }',
			'fn nested_closure_let(opt: Option<()>) { let _ = opt.map(|_| { let ink = tokens.status.wrong; Words::new("Bad", Role::Ui, ink) }); }',
			'fn match_mixed_arms(washed: bool) { let _ = match washed { true => div().bg(tokens.status.wrong_wash).child(Words::new("late", Role::Small, tokens.status.wrong)), false => div().child(Words::new("bad", Role::Small, tokens.status.wrong)) }; }',
			'fn if_else_mixed(washed: bool) { if washed { let _ = div().bg(tokens.status.wrong_wash).child(Words::new("late", Role::Small, tokens.status.wrong)); } else { let _ = Words::new("bad", Role::Small, tokens.status.wrong); } }',
			'fn ok_wash_inline() { let _ = div().bg(tokens.status.wrong_wash).child(Words::new("late", Role::Small, tokens.status.wrong)); }',
			'fn ok_wash_tuple() { let (bg, fg) = (tokens.status.wrong_wash, tokens.status.wrong); let _ = div().bg(bg).child(Words::new("Wrong", Role::Small, fg)); }',
			'fn ok_tuple_other_field() { let (label, _mark) = ("Done", tokens.status.wrong); let _ = Words::new(label, Role::Ui, tokens.text.one); }',
			'fn ok_error_ink() { let _ = Words::new("Error", Role::Ui, tokens.error_ink()); }',
			'fn ok_mark() { let _ = div().bg(tokens.status.wrong); }',
		].join("\n");
		assert.deepEqual(rawWrongWordsLines(sample), [1, 2, 3, 4, 5, 6, 7, 8, 9, 10]);
	});

	it("forbids Words::new with raw status.wrong outside status.wrong_wash across crates/app", () => {
		const hits: string[] = [];
		for (const { file, text, code } of appSources()) {
			for (const line of rawWrongWordsLines(text, code)) {
				hits.push(`${file}:${line}: use tokens.error_ink() for red words on glass (keep tokens.status.wrong only on tokens.status.wrong_wash)`);
			}
		}
		assert.deepEqual(hits, [], hits.join("\n"));
	});
});
