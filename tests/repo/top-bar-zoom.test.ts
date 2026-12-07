/**
 * The top bar and menu row use the capped bar type ladder (`1.0×..=1.25×` via `Words::fixed()` and
 * `tokens.bar_type`) instead of the page's full zoom ladder (`tokens.type_`). Every text widget in
 * top-bar files and top-bar functions must use `Words::fixed()`, bar keycaps must use
 * `keys::bar_keycap`, bar inputs must go through `field::in_bar` or `field::bar_input` (never raw
 * `Input::new` or page fields), and bar code must never read the unbounded `type_` ladder.
 */
import assert from "node:assert/strict";
import { describe, it } from "node:test";
import { appSources, readAppCode, rustFunctions, type RustToken, rustTokens } from "./rust-source.ts";

const BAR_FILES = new Set([
	"crates/app/src/look/quiet/top_bar.rs",
	"crates/app/src/look/quiet/top_bar/menus.rs",
	"crates/app/src/look/quiet/top_bar/window_keys.rs",
	"crates/app/src/look/quiet/bar_find.rs",
	"crates/app/src/look/quiet/lesson_head.rs",
	"crates/app/src/look/quiet/menu_row.rs",
	"crates/app/src/kit/cheat_sheet/head.rs",
]);

/** Mixed files that also draw non-bar dialogs/cards: only these named functions draw in the top bar. */
const BAR_FUNCTIONS = new Map<string, readonly string[]>([
	["crates/app/src/look/quiet/mock.rs", ["mock_bar_crumb", "mock_bar_actions"]],
	["crates/app/src/kit/lesson/more.rs", ["lesson_more"]],
]);

const BARE_ZOOMED_CALLS = new Set(["keycap", "cap", "on_page", "field", "well", "in_role"]);

/** Advances past a balanced `(...)` group starting at `open`, returning the index after `)`. */
function skipGroup(tokens: string[], open: number): number {
	let depth = 0;
	for (let i = open; i < tokens.length; i += 1) {
		if (tokens[i] === "(") depth += 1;
		else if (tokens[i] === ")") {
			depth -= 1;
			if (depth === 0) return i + 1;
		}
	}
	return tokens.length;
}

/** Whether tokens at `i` spell `head::name(` (since `rustTokens` emits each `:` as its own token). */
function isPathCall(tokens: string[], i: number, head: string, names: readonly string[]): string | undefined {
	if (tokens[i] !== head || tokens[i + 1] !== ":" || tokens[i + 2] !== ":" || tokens[i + 4] !== "(") return undefined;
	return names.includes(tokens[i + 3] ?? "") ? tokens[i + 3] : undefined;
}

/** Finds every zoomed text, keycap, input, field or type-scale reference in a token slice. */
function zoomedBarUsesInTokens(rawTokens: readonly RustToken[]): string[] {
	const tokens = rawTokens.map((token) => token.text);
	const found: string[] = [];
	for (let i = 0; i < tokens.length; i += 1) {
		if (isPathCall(tokens, i, "Words", ["new"])) {
			let cur = skipGroup(tokens, i + 4);
			let fixed = false;
			while (tokens[cur] === "." && tokens[cur + 2] === "(") {
				if (tokens[cur + 1] === "fixed") fixed = true;
				cur = skipGroup(tokens, cur + 2);
			}
			if (!fixed) found.push("Words::new(...) without .fixed()");
		} else if (isPathCall(tokens, i, "Input", ["new"])) {
			found.push("Input::new(...)");
		} else {
			const keyFn = isPathCall(tokens, i, "keys", ["keycap", "cap"]);
			const fieldFn = isPathCall(tokens, i, "field", ["on_page", "field", "well"]);
			const wordFn = isPathCall(tokens, i, "words", ["in_role"]);
			const bare = BARE_ZOOMED_CALLS.has(tokens[i] ?? "") && tokens[i + 1] === "(" && !["fn", ".", ":"].includes(tokens[i - 1] ?? "");
			if (keyFn) found.push(`keys::${keyFn}(...)`);
			else if (fieldFn) found.push(`field::${fieldFn}(...)`);
			else if (wordFn) found.push(`words::${wordFn}(...)`);
			else if (bare) found.push(`${tokens[i]}(...)`);
			else if (tokens[i] === "." && tokens[i + 1] === "type_") found.push(".type_");
		}
	}
	return found;
}

function zoomedBarUses(text: string, code = readAppCode(text).code): string[] {
	return zoomedBarUsesInTokens(rustTokens(text, code));
}

describe("top bar zoom", () => {
	it("catches unfixed Words, raw Input, zoomed keycaps/fields/roles and scaled type_ while allowing fixed bar calls", () => {
		const bad = [
			'let a = Words::new("Home", Role::Ui, fg).named("nav", "home");',
			'let b = keys::keycap("find", ink, "head", "find-key");',
			'let b2 = keys::cap("⌘F", ink, "head", "find-key");',
			'let b3 = keycap("find", ink, "head", "find-key");',
			'let b4 = cap("⌘F", ink, "head", "find-key");',
			"let c = tokens.type_.ui.size;",
			"let c2 = &tokens.type_;",
			'let d = field::on_page("head", "rename", state, None, window, cx);',
			'let d2 = field::field("head", "rename", state, None, window, cx);',
			'let d3 = field::well(spec, inner, window, cx);',
			'let d4 = on_page("head", "rename", state, None, window, cx);',
			'let d5 = field("head", "rename", state, None, window, cx);',
			'let d6 = well(spec, inner, window, cx);',
			"let e = words::in_role(Role::Ui, tokens);",
			"let e2 = in_role(Role::Ui, tokens);",
			"let f = Input::new(state);",
		].join("\n");
		assert.deepEqual(zoomedBarUses(bad), [
			"Words::new(...) without .fixed()",
			"keys::keycap(...)",
			"keys::cap(...)",
			"keycap(...)",
			"cap(...)",
			".type_",
			".type_",
			"field::on_page(...)",
			"field::field(...)",
			"field::well(...)",
			"on_page(...)",
			"field(...)",
			"well(...)",
			"words::in_role(...)",
			"in_role(...)",
			"Input::new(...)",
		]);

		const good = [
			'let a = Words::new("Home", Role::Ui, fg).fixed().named("nav", "home").medium();',
			'let b = keys::bar_keycap("find", ink, "head", "find-key");',
			"let c = tokens.bar_type.ui.size;",
			'let d = field::in_bar("head", "rename", state, None, window, cx);',
			"let e = field::bar_input(state, Role::Ui, ink, px(30.), px(4.), cx);",
			"let well = div(); let field = Some(state);",
			'// Words::new("comment", Role::Ui, fg) tokens.type_ Input::new(state)',
		].join("\n");
		assert.deepEqual(zoomedBarUses(good), []);

		const mixed = [
			'fn bar_part() { let _ = Words::new("More", Role::Ui, fg).fixed(); }',
			'fn dialog_part() { let _ = Words::new("Stats", Role::Display, fg); }',
		].join("\n");
		const fns = rustFunctions(rustTokens(mixed));
		assert.deepEqual(zoomedBarUsesInTokens(fns.find((f) => f.name === "bar_part")!.body), []);
		assert.deepEqual(zoomedBarUsesInTokens(fns.find((f) => f.name === "dialog_part")!.body), ["Words::new(...) without .fixed()"]);
	});

	it("keeps every top-bar file and top-bar function on the capped bar text scale", () => {
		const seenFiles = new Set<string>();
		const seenFunctions = new Set<string>();
		const problems: string[] = [];
		for (const { file, text, code } of appSources()) {
			if (BAR_FILES.has(file)) {
				seenFiles.add(file);
				for (const hit of zoomedBarUses(text, code)) problems.push(`${file}: ${hit}`);
			}
			const wantedFns = BAR_FUNCTIONS.get(file);
			if (wantedFns) {
				const byName = new Map(rustFunctions(rustTokens(text, code)).map((fn) => [fn.name, fn]));
				for (const name of wantedFns) {
					const fn = byName.get(name);
					if (!fn) continue;
					seenFunctions.add(`${file}::${name}`);
					for (const hit of zoomedBarUsesInTokens(fn.body)) problems.push(`${file}::${name}: ${hit}`);
				}
			}
		}
		assert.deepEqual([...seenFiles].sort(), [...BAR_FILES].sort(), "a top-bar file moved: update BAR_FILES in tests/repo/top-bar-zoom.test.ts");
		const expectedFunctions = [...BAR_FUNCTIONS.entries()].flatMap(([file, names]) => names.map((name) => `${file}::${name}`)).sort();
		assert.deepEqual([...seenFunctions].sort(), expectedFunctions, "a top-bar function moved: update BAR_FUNCTIONS in tests/repo/top-bar-zoom.test.ts");
		assert.deepEqual(problems, [], `Top bar text must use the capped bar scale (Words::fixed / bar_type), not unbounded type_:\n${problems.join("\n")}`);
	});
});
