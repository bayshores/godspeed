/**
 * Words on the screen never use a dot as a divider ("From earlier · Bayes' rule", "12 pages · ~4k").
 * A string or char the app builds never holds a dot (· • ∙ ⋅ ・ ‧ ⸱ ･ ◦) beside a space, at its own
 * edge, or between two `{...}` placeholders, with escapes read as the characters they make, and no
 * char is made from a dot's number (`char::from_u32(0xB7)`). Neither does What's new
 * (crates/core/src/records/changelog.json). A string that never reaches the screen (text only the
 * teacher's tools read, or Claude Code's own text the app takes apart) is named with its file and
 * its exact text in tests/repo/exceptions/dot-dividers.json, and a name that no longer matches fails.
 *
 * No string the gpui app (crates/app) builds holds an em-dash (—), and neither does What's new. No
 * such string divides with an en-dash (–) beside a space or between two `{...}` placeholders; one
 * between numbers or alone is not a divider. The other crates' strings are the teacher's prompts and
 * tool text, which the learner does not read.
 *
 * No such string holds a curly apostrophe (’) between two letters, or ends in three dots after a word
 * where the rest write the one sign "…", so one card never shows both kinds.
 */
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import path from "node:path";
import { describe, it } from "node:test";
import { appSources, readAppCode, rustTokens, stringValue } from "./rust-source.ts";

const root = path.resolve(import.meta.dirname, "../..");
const CHANGELOG = "crates/core/src/records/changelog.json";
const DOTS = "·•∙⋅・‧⸱･◦";
const DIVIDES = new RegExp(`(^|\\s)[${DOTS}]|[${DOTS}](\\s|$)|\\}[${DOTS}]\\{`);
const EM_DASH = "—";
const EN_DASH_DIVIDES = /\s–(\s|$)|(^|\s)–\s|\}–\{/;
const OTHER_KIND = /\p{L}’\p{L}|[\p{L}}]\.\.\.$/u;
const APP = "crates/app/";

/** Whether a string or char token's value divides with a dot: a char that is a dot, or a dot beside a space or at the edge. */
function divides(token: string): boolean {
	const value = stringValue(token);
	return token.replace(/^b/, "").startsWith("'") ? DOTS.includes(value) : DIVIDES.test(value);
}

/** Whether `tokens[i..]` makes a char from a dot's number: `from_u32(0xB7)`. */
function dotFromNumber(tokens: readonly { text: string }[], i: number): boolean {
	if (!/^from_u32(?:_unchecked)?$/.test(tokens[i]!.text) || tokens[i + 1]?.text !== "(") return false;
	const n = /^(0x[0-9a-fA-F_]+|\d+)(?:u32)?$/.exec(tokens[i + 2]?.text ?? "")?.[1];
	return n !== undefined && DOTS.includes(String.fromCodePoint(Number(n.replaceAll("_", ""))));
}

/** The strings and chars of `text`, in the code the app builds, that divide with a dot, each as written with its line. */
function dividers(text: string, code = readAppCode(text).code): { line: number; literal: string }[] {
	const tokens = rustTokens(text, code);
	return tokens
		.filter((token, i) => (/^(?:b|r#*|br#*)?["']/.test(token.text) && divides(token.text)) || dotFromNumber(tokens, i))
		.map((token) => ({ line: text.slice(0, token.at).split("\n").length, literal: token.text }));
}

/** The lines of `text`, in the code the app builds, whose strings hold an em-dash or divide with an en-dash. */
function dashLines(text: string, code = readAppCode(text).code): number[] {
	return rustTokens(text, code)
		.filter((token) => /^(?:b|r#*|br#*)?["']/.test(token.text))
		.filter((token) => stringValue(token.text).includes(EM_DASH) || EN_DASH_DIVIDES.test(stringValue(token.text)))
		.map((token) => text.slice(0, token.at).split("\n").length);
}

/** The lines of `text`, in the code the app builds, whose strings hold a curly apostrophe or end a word in three dots. */
function otherKindLines(text: string, code = readAppCode(text).code): number[] {
	return rustTokens(text, code)
		.filter((token) => /^(?:b|r#*|br#*)?"/.test(token.text) && OTHER_KIND.test(stringValue(token.text)))
		.map((token) => text.slice(0, token.at).split("\n").length);
}

/** Every string in What's new that holds `mark`. */
function changelogHolding(value: unknown, mark: RegExp): string[] {
	if (typeof value === "string") return mark.test(value) ? [value] : [];
	if (Array.isArray(value)) return value.flatMap((item) => changelogHolding(item, mark));
	if (value && typeof value === "object") return Object.values(value).flatMap((item) => changelogHolding(item, mark));
	return [];
}

describe("dot dividers", () => {
	const allowed = JSON.parse(readFileSync(path.join(root, "tests/repo/exceptions/dot-dividers.json"), "utf-8")) as Record<string, string>;
	const found = appSources().flatMap(({ file, text, code }) => dividers(text, code).map(({ line, literal }) => ({ where: `${file}:${line}`, name: `${file}: ${literal}` })));

	it("are in no string the app builds, outside the strings that never reach the screen", () => {
		const shown = found.filter(({ name }) => !(name in allowed)).map(({ where, name }) => `${where} ${name.slice(name.indexOf(": ") + 2)}`);
		assert.deepEqual(shown, [], `Say it as two parts or a plain phrase, not with a dot:\n${shown.join("\n")}`);
	});

	it("are listed only where such a string is still written", () => {
		const names = new Set(found.map(({ name }) => name));
		const stale = Object.keys(allowed).filter((name) => !names.has(name));
		assert.deepEqual(stale, [], `These listed strings are gone or changed: take them off tests/repo/exceptions/dot-dividers.json:\n${stale.join("\n")}`);
	});

	it("are in nothing What's new says", () => {
		const said = changelogHolding(JSON.parse(readFileSync(path.join(root, CHANGELOG), "utf-8")), DIVIDES);
		assert.deepEqual(said, [], `${CHANGELOG} divides with a dot:\n${said.join("\n")}`);
	});

	it("leave no em-dash or dividing en-dash in a string the gpui app builds, and no em-dash in What's new", () => {
		const shown = appSources()
			.filter(({ file }) => file.startsWith(APP))
			.flatMap(({ file, text, code }) => dashLines(text, code).map((line) => `${file}:${line}`));
		const said = changelogHolding(JSON.parse(readFileSync(path.join(root, CHANGELOG), "utf-8")), new RegExp(EM_DASH));
		assert.deepEqual([...shown, ...said], [], `Use a comma, a period or two sentences, not an em-dash:\n${[...shown, ...said].join("\n")}`);
		const source = ['let a = "Saved — open it";', 'let b = "\\u{2014}";', "// a — b", 'let c = "a - b";', 'let d = "Midterm – 3 days";', 'let e = format!("{a}–{b}");', 'let f = "pages 3–5";', 'let g = "–";', 'let h = "{name} –";'];
		assert.deepEqual(dashLines(source.join("\n")), [1, 2, 5, 6, 9]);
	});

	it("write one kind of apostrophe and one kind of ellipsis in the gpui app", () => {
		const shown = appSources()
			.filter(({ file }) => file.startsWith(APP))
			.flatMap(({ file, text, code }) => otherKindLines(text, code).map((line) => `${file}:${line}`));
		const said = changelogHolding(JSON.parse(readFileSync(path.join(root, CHANGELOG), "utf-8")), OTHER_KIND);
		assert.deepEqual([...shown, ...said], [], `Write a straight apostrophe (') and the one sign "…":\n${[...shown, ...said].join("\n")}`);
		const source = ['let a = "You’re all set.";', 'let b = "You\'re all set.";', "// you’re", 'let c = text.replace(\'’\', "\'");', 'let d = "Saving...";', 'let e = format!("Opening {name}...");', 'let f = "tvly-...";', 'let g = "Saving…";'];
		assert.deepEqual(otherKindLines(source.join("\n")), [1, 5, 6]);
	});

	it("are found however they are written, and not in a comment, a test or a dot between two words", () => {
		const source = [
			'let a = format!("From earlier · {topic}");',
			'let b = r#"x · y"#;',
			'let c = "\\u{b7} ~4k";',
			"let d = format!(\"{x}{}\", '·');",
			'let e = "a • b";',
			'let f = "a ∙ b";',
			'let g = "a ⋅ b";',
			'let h = "a ・ b";',
			'let i = concat!("12 pages ", "· ~4k");',
			'let j = format!("{x} ·");',
			'let k = parts.join(" ·\\u{20}");',
			'let n = format!("{name}·{count} topics");',
			'let o = "Midterm ‧ 3 days";',
			'let p = "a ⸱ b";',
			'let q = "a ･ b";',
			'let r = "a ◦ b";',
			"let s = char::from_u32(0xB7);",
			"let t = char::from_u32(183);",
			"// a · b",
			'let l = "a·b";',
			'let u = format!("{a}·b");',
			"let v = char::from_u32(0x41);",
			"#[cfg(test)]",
			'fn t() { let m = "p · q"; }',
		].join("\n");
		assert.deepEqual(
			dividers(source).map(({ line }) => line),
			[1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18],
		);
	});
});
