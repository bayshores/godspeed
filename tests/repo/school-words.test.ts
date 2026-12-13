/**
 * godspeed is for any learner, not only students. No string built in the gpui app (crates/app),
 * the agent crate (crates/agent/src) or crates/core/src/spaces/space_tool_text.rs, and no file
 * under crates/agent/prompts, crates/services/folder-files or crates/services/src/workspace/tools.json,
 * says "university" or holds a course code (two to four capital letters, a space, then digits:
 * "MATH 20C", "CSE 21"). A real need is named with its file and its exact text in
 * tests/repo/exceptions/school-words.json, and a name that no longer matches fails.
 */
import assert from "node:assert/strict";
import { readdirSync, readFileSync } from "node:fs";
import path from "node:path";
import { describe, it } from "node:test";
import { appSources, readAppCode, rustTokens } from "./rust-source.ts";

const root = path.resolve(import.meta.dirname, "../..");
const RUST_SCOPES = ["crates/app/", "crates/agent/src/", "crates/core/src/spaces/space_tool_text.rs"] as const;
const TEXT_DIRS = ["crates/agent/prompts", "crates/services/folder-files"] as const;
const TEXT_FILES = ["crates/services/src/workspace/tools.json"] as const;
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

/** Whether `file` sits in `scope` (a folder ending in `/` or one file path). */
function matchesScope(file: string, scope: string): boolean {
	return scope.endsWith("/") ? file.startsWith(scope) : file === scope;
}

describe("school words", () => {
	const allowed = JSON.parse(readFileSync(path.join(root, "tests/repo/exceptions/school-words.json"), "utf-8")) as Record<string, string>;
	const sources = appSources();
	const inRust = sources
		.filter(({ file }) => RUST_SCOPES.some((scope) => matchesScope(file, scope)))
		.flatMap(({ file, text, code }) => appStrings(text, code).map(({ line, literal }) => ({ where: `${file}:${line}`, name: `${file}: ${literal}` })));
	const inText = [...TEXT_DIRS.flatMap((dir) => filesUnder(dir)), ...TEXT_FILES].flatMap((file) =>
		readFileSync(path.join(root, file), "utf-8")
			.split("\n")
			.flatMap((text, at) => schoolWords(text).map((word) => ({ where: `${file}:${at + 1}`, name: `${file}: ${word}` }))),
	);
	const found = [...inRust, ...inText];

	it("checks every listed Rust scope", () => {
		const missing = RUST_SCOPES.filter((scope) => !sources.some(({ file }) => matchesScope(file, scope)));
		assert.deepEqual(missing, [], `These listed Rust scopes matched no file in appSources():\n${missing.join("\n")}`);
	});

	it("are in no checked Rust string, prompt or tool text, outside the listed needs", () => {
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
		assert.deepEqual(schoolWords('"description": "Short plain title, e.g. \\"Update CSE 21 deadlines\\"."'), ["CSE 21"]);
		assert.deepEqual(schoolWords("Spanish, Calculus or Guitar, Q 3, 2 PM, Universityville"), []);
	});
});
