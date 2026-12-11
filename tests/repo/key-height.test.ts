/**
 * No key is smaller than a key (`size.key`, 40 points), outside the top bar, whose keys are its
 * tiles' height. A key's builder chain (`Key::new(...)` or a `keys::` builder, then its
 * `.method(...)` calls) outside the top-bar modules sets `.h(...)`, `.min_h(...)` or `.size(...)`
 * only to 40 or more: a number, a constant of its file or a value of the look
 * (`look/quiet/tokens.rs`) that comes to 40 or more. A key inside a row or a field is as tall as
 * what holds it (`docs/ui-rules.md`), by `.held(...)` or a height of its holder, and each such call
 * is listed in `exceptions/key-height-held.json` by file and call, with `, N times` after it when N
 * keys of the file make it, so one more key is a finding. A row in a list (`.list_row()`) is
 * not a key: it keeps its height, at least a row's least (`ROW_LEAST` in the gate's rules), by the
 * owner's decision.
 *
 * This is a quick first net that reads text. The layout gate's height rule (`rules::accessibility`)
 * measures every pressable thing on every screen it draws, and it is the check that holds the rule.
 */
import assert from "node:assert/strict";
import { existsSync, readFileSync } from "node:fs";
import path from "node:path";
import { describe, it } from "node:test";
import { appSources, keyChains, readAppCode, rustTokens, splitBarCode } from "./rust-source.ts";

const root = path.resolve(import.meta.dirname, "../..");
const KEY_H = 40;
/** A list row's least height, read from the gate's rules, which hold it on every screen. */
const ROW_H = Number(/\bconst ROW_LEAST: f32 = ([\d.]+);/.exec(readFileSync(path.join(root, "crates/app/src/layout_check/rules.rs"), "utf-8"))?.[1]);
const SIZERS = new Set(["h", "min_h", "max_h", "size"]);
/**
 * The sizing helpers with the size in their name (`size_full` and the numbered ones), which this reader cannot weigh.
 * `h_auto` passes with a `.min_h(...)` of a key or more in the same chain, and `min_h_0` sets nothing.
 */
const NAMED_SIZE = /^(?:h|min_h|max_h|size)_\w+$/;

/** Keys inside a row or a field, as tall as what holds them: by file, the call as written, and how many keys make it. */
const HELD_BY: Record<string, Record<string, number>> = {};
for (const entry of Object.keys(JSON.parse(readFileSync(path.join(root, "tests/repo/exceptions/key-height-held.json"), "utf-8")) as Record<string, string>)) {
	const [file, listed] = entry.split(": ");
	const [, call, times] = /^(.*?)(?:, (\d+) times)?$/.exec(listed!)!;
	HELD_BY[file!] = { ...HELD_BY[file!], [call!]: times ? Number(times) : 1 };
}

/** The look's values in points, as `group.field` (`size.key`, `menu.row`), from `look/quiet/tokens.rs`. */
function lookValues(): Map<string, number> {
	const text = readFileSync(path.join(root, "crates/app/src/look/quiet/tokens.rs"), "utf-8");
	const values = new Map<string, number>();
	for (const [, group, body] of text.matchAll(/\b(\w+): \w+ \{([^{}]*)\}/g)) {
		for (const [, field, n] of body!.matchAll(/\b(\w+): px\(([\d.]+)\)/g)) values.set(`${group}.${field}`, Number.parseFloat(n!));
	}
	const sizes = /fn sizes\(\) -> Sizes \{\s*Sizes \{([^}]*)\}/.exec(text)?.[1] ?? "";
	for (const [, field, n] of sizes.matchAll(/\b(\w+): px\(([\d.]+)\)/g)) values.set(`size.${field}`, Number.parseFloat(n!));
	return values;
}

/** The constants of a file that are a number of points: `const A: f32 = 36.;`, `const B: Pixels = px(30.);`. */
function constants(code: string): Map<string, number> {
	return new Map([...code.matchAll(/\bconst (\w+): (?:f32|Pixels) = (?:px\()?([\d.]+)\)?;/g)].map(([, name, n]) => [name!, Number.parseFloat(n!)]));
}

/**
 * The point constants `file` takes from another file of the app by `use super::…` or `use crate::…`,
 * as that file writes them.
 */
function importedConstants(file: string, code: string): Map<string, number> {
	const found = new Map<string, number>();
	const dir = path.dirname(file);
	const parent = path.basename(file) === "mod.rs" ? path.dirname(dir) : dir;
	for (const [, base, modules, group, single] of code.matchAll(/\buse (super|crate)((?:::\w+)+)::(?:\{([^}]*)\}|(\w+));/g)) {
		const names = (group ?? single!).split(",").map((name) => name.trim());
		const from = path.join(base === "crate" ? "crates/app/src" : parent, ...modules!.split("::").filter(Boolean));
		const there = [`${from}.rs`, path.join(from, "mod.rs")].find((candidate) => existsSync(path.join(root, candidate)));
		if (!there) continue;
		const theirs = constants(readFileSync(path.join(root, there), "utf-8"));
		for (const name of names) if (theirs.has(name)) found.set(name, theirs.get(name)!);
	}
	return found;
}

/** What a height argument comes to in points, or undefined when it is not known here. */
function points(arg: string, consts: Map<string, number>, look: Map<string, number>): number | undefined {
	const inner = /^px\((.+)\)$/.exec(arg)?.[1] ?? arg;
	if (/^[\d.]+$/.test(inner)) return Number.parseFloat(inner);
	if (consts.has(inner)) return consts.get(inner);
	const field = /(?:^|\.)(\w+\.\w+)$/.exec(inner)?.[1];
	return field ? look.get(field) : undefined;
}

/** Each key chain line in `text` that sets a height under a key's or one not known here, and each use of the top bar's key size. */
function smallKeyLines(text: string, code = readAppCode(text).code, held: Record<string, number> = {}, look = lookValues(), imported = new Map<string, number>()): string[] {
	const consts = new Map([...imported, ...constants(code)]);
	const line = (at: number) => text.slice(0, at).split("\n").length;
	const hits: string[] = [];
	const made = new Map<string, number>();
	for (const { calls: chain } of keyChains(rustTokens(text, code))) {
		const least = chain.some(({ method }) => method === "list_row") ? ROW_H : KEY_H;
		const keyHighAtLeast = chain.some(({ method, arg }) => method === "min_h" && (points(arg, consts, look) ?? 0) >= least);
		for (const { method, arg, at: where } of chain) {
			const call = `${method}(${arg})`;
			if (call in held) {
				made.set(call, (made.get(call) ?? 0) + 1);
				if (made.get(call)! > held[call]!) hits.push(`line ${line(where)}: .${call} is one more than the ${held[call]} listed in exceptions/key-height-held.json`);
				continue;
			}
			if (method === "held") hits.push(`line ${line(where)}: .held(${arg}) is not listed in exceptions/key-height-held.json`);
			const free = method === "min_h_0" || (method === "h_auto" && keyHighAtLeast);
			if (NAMED_SIZE.test(method) && !free) hits.push(`line ${line(where)}: .${call} is not known to be a key high`);
			if (SIZERS.has(method)) {
				const n = points(arg, consts, look);
				if (n === undefined) hits.push(`line ${line(where)}: .${call} is not known to be a key high`);
				else if (n < least) hits.push(`line ${line(where)}: .${call} is ${n}`);
			}
		}
	}
	return hits;
}

/** How many times each call is made on a key's chain in the code of `text`, its comments and strings left out. */
function chainCalls(text: string): Map<string, number> {
	const made = new Map<string, number>();
	for (const { calls } of keyChains(rustTokens(text, readAppCode(text).code))) {
		for (const { method, arg } of calls) made.set(`${method}(${arg})`, (made.get(`${method}(${arg})`) ?? 0) + 1);
	}
	return made;
}

function allHits(look: Map<string, number>): string[] {
	return appSources().flatMap(({ file, text, code }) => smallKeyLines(text, splitBarCode(file, text, code).rest, HELD_BY[file], look, importedConstants(file, code)).map((hit) => `${file}: ${hit}`));
}

describe("key height", () => {
	it("is a key's outside the top bar, or the row's or field's that holds the key", () => {
		const look = lookValues();
		assert.equal(look.get("size.key"), KEY_H, "the look's key is no longer 40 points: change KEY_H with it");
		assert.ok(ROW_H > 0, "no const ROW_LEAST found in the gate's rules");
		const hits = allHits(look);
		assert.deepEqual(hits, [], `No key is smaller than size.key (40) outside the top bar:\n${hits.join("\n")}`);
	});

	it("lists in exceptions/key-height-held.json only heights still set, by as many keys as listed", () => {
		const stale = Object.entries(HELD_BY).flatMap(([file, calls]) => {
			const made = chainCalls(readFileSync(path.join(root, file), "utf-8"));
			return Object.entries(calls)
				.filter(([call, times]) => (made.get(call) ?? 0) < times)
				.map(([call, times]) => `${file}: ${call}, listed for ${times}, made by ${made.get(call) ?? 0}`);
		});
		assert.deepEqual(stale, [], `Take these off exceptions/key-height-held.json, or lower their count:\n${stale.join("\n")}`);
	});

	it("is read from a key's whole chain, its constants and the look, and not from a box or a comment", () => {
		const look = new Map([["size.key", 40], ["size.chip", 24], ["menu.row", 40]]);
		const source = [
			'let a = Key::new(ctl("p", "a"), KeyKind::Row).tip("A").h(px(30.)).child(x);',
			'let b = keys::icon("p", "b", glyph, "B", cx).size(px(26.));',
			'let c = super::keys::close("p", "c", cx)',
			"	.size(px(24.));",
			"let d = Key::new(id, KeyKind::Tile).size(tokens.size.bar_tile);",
			"let e = div().h(px(30.)).child(Key::new(id, KeyKind::Row).h(tokens.size.key));",
			"// Key::new(id, KeyKind::Row).h(px(20.))",
			"let f = Key::new(id, KeyKind::Row).h(px(40.)).size(px(48.)).h(tokens.menu.row);",
			'let g = keys::plain("p", "g", "Go", cx).on_click(move |_, _, _| run(px(10.)));',
			"let h = Key::new(id, KeyKind::Tile).snug().min_h(px(30.));",
			"const TALL: f32 = 36.;",
			"let i = Key::new(id, KeyKind::Tile).h(px(TALL)).min_h(tokens.size.chip);",
			"let j = Key::new(id, KeyKind::Row).h(inner).h(row_h).held(px(4.));",
			"let k = Key::new(id, KeyKind::Row).held(px(ROOM));",
			"let l = Key::new(id, KeyKind::Row).h(tokens.size.key).max_h(px(20.)).h_8().size_full().h_auto();",
			"let m = Key::new(id, KeyKind::Row).h_auto().min_h(tokens.size.key).min_h_0();",
			"let n = Key::new(id, KeyKind::Row).list_row().min_h(px(30.)).h_auto();",
			"let o = Key::new(id, KeyKind::Row).list_row().h(px(28.));",
			"let p = Key::new(id, KeyKind::Row).held(px(ROOM));",
		].join("\n");
		assert.deepEqual(smallKeyLines(source, undefined, { "h(row_h)": 1, "held(px(ROOM))": 1 }, look), [
			"line 1: .h(px(30.)) is 30",
			"line 2: .size(px(26.)) is 26",
			"line 4: .size(px(24.)) is 24",
			"line 5: .size(tokens.size.bar_tile) is not known to be a key high",
			"line 10: .min_h(px(30.)) is 30",
			"line 12: .h(px(TALL)) is 36",
			"line 12: .min_h(tokens.size.chip) is 24",
			"line 13: .h(inner) is not known to be a key high",
			"line 13: .held(px(4.)) is not listed in exceptions/key-height-held.json",
			"line 15: .max_h(px(20.)) is 20",
			"line 15: .h_8() is not known to be a key high",
			"line 15: .size_full() is not known to be a key high",
			"line 15: .h_auto() is not known to be a key high",
			"line 18: .h(px(28.)) is 28",
			"line 19: .held(px(ROOM)) is one more than the 1 listed in exceptions/key-height-held.json",
		]);
		const counted = chainCalls("let a = Key::new(id, KeyKind::Row).h(row_h(cx));\n// let b = Key::new(id, KeyKind::Row).h(row_h(cx));\nlet c = \"Key::new(id, KeyKind::Row).h(row_h(cx))\";");
		assert.equal(counted.get("h(row_h(cx))"), 1, "a call in a comment or a string is not made");
	});

	it("reads a constant another file of the app writes, taken by use super:: or use crate::", () => {
		const theirs = constants(readFileSync(path.join(root, "crates/app/src/kit/teacher_sheet.rs"), "utf-8"));
		assert.ok(theirs.has("ROW_H") && theirs.has("ROW_PAD"), "the teacher's sheet no longer writes ROW_H and ROW_PAD: pick other constants here");
		const code = "use super::teacher_sheet::{NAME, ROW_H};\nuse crate::kit::teacher_sheet::ROW_PAD;";
		assert.deepEqual(importedConstants("crates/app/src/kit/teacher_sheet_rows.rs", code), new Map([["ROW_H", theirs.get("ROW_H")], ["ROW_PAD", theirs.get("ROW_PAD")]]));
		assert.deepEqual(importedConstants("crates/app/src/kit/graph/mod.rs", "use super::teacher_sheet::ROW_H;"), new Map([["ROW_H", theirs.get("ROW_H")]]));
		assert.deepEqual(importedConstants("crates/app/src/kit/graph/mod.rs", "use super::nowhere::ROW_H;"), new Map());
	});
});
