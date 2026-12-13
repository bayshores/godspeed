/**
 * A lesson never makes the learner click to go on. Two halves of one rule:
 *
 * - The teacher's words (every prompt file in crates/agent/prompts, and the strings of the tool
 *   texts in crates/core/src/contracts and crates/agent/src/tools) never tell it to end its turn and
 *   wait for a go-ahead, a continue or a confirmation, as "the next problem waits for their
 *   go-ahead", "end turn ... go-ahead", "the pause" or "ask them to confirm plan" did.
 * - No string the gpui app builds is a pacing key's words: "Continue", "Next problem", "Start
 *   problem ...", "Done for today" or "Go on".
 *
 * The one pause kept, after a problem given up, when the learner reads its shown solution, and keys
 * that are not a lesson's pacing (a resume link, a setup step), are named by file and exact sentence
 * or string in tests/repo/exceptions/no-pacing.json, each with its reason; a name that no longer
 * matches fails.
 */
import assert from "node:assert/strict";
import { readdirSync, readFileSync } from "node:fs";
import path from "node:path";
import { describe, it } from "node:test";
import { appSources, readAppCode, rustFiles, rustTokens, stringValue } from "./rust-source.ts";

const root = path.resolve(import.meta.dirname, "../..");
const PROMPTS = "crates/agent/prompts";
const TOOL_TEXT = ["crates/core/src/contracts/", "crates/agent/src/tools/"];
const WAITS = [
	/\bwaits? for (?:the |their |an? )?(?:learner's )?(?:explicit )?go-ahead/i,
	/\b(?:only on|until) (?:the |their |an? )?(?:learner's )?(?:explicit )?go-ahead/i,
	/\bend (?:your |its )?turn\b[^.]*\b(?:go-ahead|continue|keep going|confirm)/i,
	/\bwait for (?:a |the |their )?(?:continue|keep going|next problem|confirmation)/i,
	/\bthe pause\b/i,
	/\bbetween problems\b[^.]*\bend (?:your |its )?turn/i,
	/\bconfirm (?:the )?plan\b/i,
	/\bpresenting ends your turn\b/i,
];
const PACING_KEY = /^(?:Continue|Next problem|Start problem\b.*|Done for today|Go on)[.!]?$/;

/** The sentence of `text` around `at`: from the last sentence end or line break before it to the next one. */
function sentenceAt(text: string, at: number): string {
	const before = text.slice(0, at);
	const start = Math.max(before.lastIndexOf("\n"), ...[...before.matchAll(/[.!?](?=\s)/g)].map((m) => m.index!)) + 1;
	const after = /[.!?](?=\s|$)|\n/.exec(text.slice(at));
	return text.slice(start, after ? at + after.index + (after[0] === "\n" ? 0 : 1) : text.length).trim();
}

/** Each sentence of `text` that tells the teacher to wait for a go-ahead, once. */
function waits(text: string): string[] {
	return [...new Set(WAITS.flatMap((rule) => [...text.matchAll(new RegExp(rule, "gi"))].map((m) => sentenceAt(text, m.index!))))];
}

/** Every prompt file, by its path. */
function promptFiles(dir = PROMPTS): string[] {
	return readdirSync(path.join(root, dir), { withFileTypes: true }).flatMap((entry) => {
		const file = `${dir}/${entry.name}`;
		if (entry.isDirectory()) return promptFiles(file);
		return entry.name.endsWith(".md") ? [file] : [];
	});
}

/** The values of the strings in the code `text` builds. */
function strings(text: string, code = readAppCode(text).code): string[] {
	return rustTokens(text, code)
		.filter((token) => /^(?:b|r#*|br#*)?"/.test(token.text))
		.map((token) => stringValue(token.text));
}

describe("no pacing clicks", () => {
	const allowed = JSON.parse(readFileSync(path.join(root, "tests/repo/exceptions/no-pacing.json"), "utf-8")) as Record<string, string>;
	const said = [
		...promptFiles().flatMap((file) => waits(readFileSync(path.join(root, file), "utf-8")).map((sentence) => `${file}: ${sentence}`)),
		...rustFiles()
			.filter(({ file, testOnly }) => !testOnly && TOOL_TEXT.some((dir) => file.startsWith(dir)))
			.flatMap(({ file, text }) => strings(text).flatMap(waits).map((sentence) => `${file}: ${sentence}`)),
	];
	const keys = appSources()
		.filter(({ file }) => file.startsWith("crates/app/"))
		.flatMap(({ file, text, code }) => strings(text, code).filter((value) => PACING_KEY.test(value.trim())).map((value) => `${file}: "${value}"`));

	it("leave the teacher no rule to end its turn and wait for a go-ahead", () => {
		const found = [...new Set(said)].filter((name) => !(name in allowed));
		assert.deepEqual(found, [], `The teacher goes on in the same reply; only a shown solution waits:\n${found.join("\n")}`);
	});

	it("leave the app no pacing key's words", () => {
		const found = [...new Set(keys)].filter((name) => !(name in allowed));
		assert.deepEqual(found, [], `A lesson goes on by itself; no key to press to go on:\n${found.join("\n")}`);
	});

	it("are listed only where such a sentence or string is still written", () => {
		const names = new Set([...said, ...keys]);
		const stale = Object.keys(allowed).filter((name) => !names.has(name));
		assert.deepEqual(stale, [], `These listed names are gone or changed: take them off tests/repo/exceptions/no-pacing.json:\n${stale.join("\n")}`);
	});

	it("catch the phrasings that made the teacher wait, and not the ones that go on", () => {
		const must = [
			"After a `conclude` not finishing the topic: closing words, end turn. Next step waits for go-ahead: [NEXT PROBLEM] message or their own words.",
			"Next problem only on learner's explicit go-ahead (below).",
			"**Between problems (the pause).** Every concluded problem opens a pause.",
			"5. After conclude, wait for go-ahead (*Start problem* or own words), then open first problem not done.",
			"Questions between problems: answer in text, end turn.",
			"**Presenting ends your turn.** Ask them to confirm plan before teaching.",
			"Say your closing words, then END YOUR TURN. The next problem waits for the learner's explicit go-ahead.",
			"Concludes like any other: no new problem until explicit go-ahead.",
			"Answer, then end your turn and wait for their continue.",
		];
		for (const text of must) assert.notDeepEqual(waits(text), [], text);
		const fine = [
			"After a `conclude` not finishing the topic: closing words, then go on in same reply.",
			"Ask, end turn: their answer decides next.",
			"They ask for a different problem or part: that's the go-ahead.",
			"No confirmation: after presenting, begin first node in same reply.",
		];
		for (const text of fine) assert.deepEqual(waits(text), [], text);
		assert.deepEqual(
			waits("Closing words. Then end turn; the next step waits for go-ahead (a message). Then more."),
			["Then end turn; the next step waits for go-ahead (a message)."],
		);
	});

	it("catch the pacing keys' words however the string is written, and not a longer label", () => {
		const source = ['let a = "Continue";', 'let b = format!("Start problem {n}");', 'let c = "Done for today";', 'let d = r#"Next problem"#;', 'let e = "Go on.";', 'let f = "Continue studying";', 'let g = "Start";', "// \"Continue\""].join("\n");
		assert.deepEqual(
			strings(source).filter((value) => PACING_KEY.test(value.trim())),
			["Continue", "Start problem {n}", "Done for today", "Next problem", "Go on."],
		);
	});
});
