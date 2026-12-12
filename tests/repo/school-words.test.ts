/**
 * godspeed is for any learner, not only students. No string the gpui app (crates/app) builds, and
 * no file under crates/agent/prompts, says "university" or holds a course code (two to four
 * capital letters, a space, then digits: "MATH 20C", "CSE 21"). A real need is named with its file
 * and its exact text in tests/repo/exceptions/school-words.json, and a name that no longer matches
 * fails.
 */
import assert from "node:assert/strict";
import { readdirSync, readFileSync } from "node:fs";
import path from "node:path";
import { describe, it } from "node:test";
import { appSources, readAppCode, rustTokens } from "./rust-source.ts";

const root = path.resolve(import.meta.dirname, "../..");
const APP = "crates/app/";
const PROMPTS = "crates/agent/prompts";
const COURSE_CODE = /\b[A-Z]{2,4} \d+[A-Z]?\b/g;

/** The school words in `value`: "university" in any case, and course codes in capitals only. */
function schoolWords(value: string): string[] {
	return [...(value.match(/\buniversity\b/gi) ?? []), ...(value.match(COURSE_CODE) ?? [])];
}

/** The strings of `text`, in the code the app builds, that hold a school word, each as written with its line. */
function appStrings(text: string, code = readAppCode(text).code): { line: number; literal: string }[] {
	return rustTokens(text, code)
		.filter((token) => /^(?:b|r#*|br#*)?"/.test(token.text) && schoolWords(token.text).length > 0)
		.map((token) => ({ line: text.slice(0, token.at).split("\n").length, literal: token.text }));
}

/** Every file under `dir`, as a path from the repo's root. */
function filesUnder(dir: string): string[] {
	return readdirSync(path.join(root, dir), { withFileTypes: true }).flatMap((entry) => {
		const file = `${dir}/${entry.name}`;
		return entry.isDirectory() ? filesUnder(file) : [file];
	});
}

describe("school words", () => {
	const allowed = JSON.parse(readFileSync(path.join(root, "tests/repo/exceptions/school-words.json"), "utf-8")) as Record<string, string>;
	const inApp = appSources()
		.filter(({ file }) => file.startsWith(APP))
		.flatMap(({ file, text, code }) => appStrings(text, code).map(({ line, literal }) => ({ where: `${file}:${line}`, name: `${file}: ${literal}` })));
	const inPrompts = filesUnder(PROMPTS).flatMap((file) =>
		readFileSync(path.join(root, file), "utf-8")
			.split("\n")
			.flatMap((text, at) => schoolWords(text).map((word) => ({ where: `${file}:${at + 1}`, name: `${file}: ${word}` }))),
	);
	const found = [...inApp, ...inPrompts];

	it("are in no string the gpui app builds and no prompt, outside the listed needs", () => {
		const said = found.filter(({ name }) => !(name in allowed)).map(({ where, name }) => `${where} ${name.slice(name.indexOf(": ") + 2)}`);
		assert.deepEqual(said, [], `Word it for any learner (a language, interview prep, a hobby), not a university course:\n${said.join("\n")}`);
	});

	it("are listed only where such a string is still written", () => {
		const names = new Set(found.map(({ name }) => name));
		const stale = Object.keys(allowed).filter((name) => !names.has(name));
		assert.deepEqual(stale, [], `These listed school words are gone or changed: take them off tests/repo/exceptions/school-words.json:\n${stale.join("\n")}`);
	});

	it("are found in strings and lines, and not in a comment, a test, lowercase codes or numbers alone", () => {
		const source = [
			'let a = "For example MATH 20C, Calculus III";',
			'let b = format!("{name} at a University");',
			'let c = r#"CSE 21 notes"#;',
			"// MATH 20C",
			'let d = "Chapter 3, page 21";',
			'let e = "math 20c";',
			"#[cfg(test)]",
			'fn t() { let f = "CSE 21"; }',
		].join("\n");
		assert.deepEqual(appStrings(source).map(({ line }) => line), [1, 2, 3]);
		assert.deepEqual(schoolWords("one per thing they study, like a university course or BIO 1A"), ["university", "BIO 1A"]);
		assert.deepEqual(schoolWords("Spanish, Calculus or Guitar, Q 3, 2 PM, Universityville"), []);
	});
});
