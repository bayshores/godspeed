/**
 * Guards that sending a learner message from any composer never grades or submits a question card:
 * `ChatInput::Answer` and the core answer/skip builders (`question_answer_input`,
 * `question_skip_input`) may only be used inside the explicit question-card answer, dont-know,
 * and skip submission functions, and never inside composer Send, `learner_message_input`,
 * `ask_actions`, or any other production function in `crates/app/src`. The terminal has one line
 * for both, so its `submit_answer` is reached only for a line `typed_under` reads as an answer,
 * which that function's own tests hold. Tracks multi-hop and
 * cross-file `use ... as` and `type` aliases across all production files.
 */
import assert from "node:assert/strict";
import { describe, it } from "node:test";
import { appSources, readAppCode, rustFunctions, type RustToken, rustTokens } from "./rust-source.ts";

const APP_SRC_DIR = "crates/app/src/";

/** The only files and functions in `crates/app/src` allowed to build `ChatInput::Answer`. */
const ALLOWED_ANSWER_FNS = new Map<string, ReadonlySet<string>>([
	["crates/app/src/pages/lesson_turns.rs", new Set(["submit_answer", "send_dont_know"])],
	["crates/app/src/pages/lesson_input.rs", new Set(["send_skip_question"])],
	["crates/app/src/records/lesson_panels.rs", new Set(["build_skip_input"])],
	["crates/app/src/terminal/server/typed.rs", new Set(["submit_answer"])],
]);

/** Builder functions that construct `ChatInput::Answer` on behalf of the app. */
const ANSWER_BUILDER_FNS = ["question_answer_input", "question_skip_input", "build_skip_input"] as const;

/** Composer and message-routing functions that must exist and never construct `ChatInput::Answer`. */
const GUARDED_COMPOSER_FNS = new Map<string, readonly string[]>([
	["crates/app/src/pages/lesson_input.rs", ["learner_message_input"]],
	["crates/app/src/pages/ask_actions.rs", ["submit_box", "send_idea"]],
	["crates/app/src/pages/lesson_turns.rs", ["send_idea"]],
]);

type SourceFile = { file: string; text: string; code?: string };

function lineNumberAt(text: string, offset: number): number {
	return text.slice(0, offset).split("\n").length;
}

/** Whether token index `at` sits inside a `use ...;` statement, including nested brace groups. */
function inUseStatement(tokens: readonly RustToken[], at: number): boolean {
	let depth = 0;
	for (let i = at - 1; i >= 0; i -= 1) {
		const t = tokens[i]!.text;
		if (t === "}" || t === ")" || t === "]") depth += 1;
		else if (t === "{" || t === "(" || t === "[") {
			if (depth > 0) {
				depth -= 1;
			} else if (t === "{" && ((tokens[i - 1]?.text === ":" && tokens[i - 2]?.text === ":") || tokens[i - 1]?.text === "use")) {
				continue;
			} else {
				return false;
			}
		} else if (depth === 0 && t === ";") {
			return false;
		} else if (depth === 0 && t === "use") {
			return true;
		}
	}
	return false;
}

/**
 * Propagates `use ...::Name as Alias` (and optionally `type Alias = ...::Name;`) aliases to a
 * fixed point across every file, handling multi-hop and cross-file re-exports.
 */
function collectAliases(
	tokenized: readonly { tokens: readonly RustToken[] }[],
	seeds: readonly string[],
	trackTypeAliases: boolean,
): Set<string> {
	const names = new Set(seeds);
	let changed = true;
	while (changed) {
		changed = false;
		for (const { tokens } of tokenized) {
			for (let i = 0; i < tokens.length; i += 1) {
				const cur = tokens[i]!.text;
				if (names.has(cur) && tokens[i + 1]?.text === "as" && /^[A-Za-z_]\w*$/.test(tokens[i + 2]?.text ?? "") && inUseStatement(tokens, i)) {
					const alias = tokens[i + 2]!.text;
					if (!names.has(alias)) {
						names.add(alias);
						changed = true;
					}
				}
				if (trackTypeAliases && cur === "type" && /^[A-Za-z_]\w*$/.test(tokens[i + 1]?.text ?? "") && tokens[i + 2]?.text === "=") {
					const alias = tokens[i + 1]!.text;
					let j = i + 3;
					let lastIdent = "";
					let plainPath = true;
					while (j < tokens.length && tokens[j]!.text !== ";") {
						const t = tokens[j]!.text;
						if (t === ":") {
							if (tokens[j + 1]?.text === ":") {
								j += 2;
								continue;
							}
							plainPath = false;
							break;
						}
						if (/^[A-Za-z_]\w*$/.test(t)) {
							lastIdent = t;
							j += 1;
						} else {
							plainPath = false;
							break;
						}
					}
					if (plainPath && tokens[j]?.text === ";" && names.has(lastIdent) && !names.has(alias)) {
						names.add(alias);
						changed = true;
					}
				}
			}
		}
	}
	return names;
}

/** Finds every disallowed `ChatInput::Answer`, variant/glob import, or answer-builder call across `files`. */
function forbiddenAnswerViolations(files: readonly SourceFile[], allowedByFile: ReadonlyMap<string, ReadonlySet<string>>): string[] {
	const tokenized = files.map((entry) => {
		const code = entry.code ?? readAppCode(entry.text).code;
		return { file: entry.file, text: entry.text, tokens: rustTokens(entry.text, code) };
	});
	const inputNames = collectAliases(tokenized, ["ChatInput"], true);
	const builderNames = collectAliases(tokenized, ANSWER_BUILDER_FNS, false);
	const empty = new Set<string>();
	const hits: string[] = [];

	for (const { file, text, tokens } of tokenized) {
		const allowedFns = allowedByFile.get(file) ?? empty;
		const fnSpans = rustFunctions(tokens)
			.filter((fn) => fn.body.length >= 2)
			.map((fn) => ({ name: fn.name, start: fn.body[0]!.at, end: fn.body[fn.body.length - 1]!.at }));
		const enclosingFn = (offset: number): string | undefined => {
			let best: { name: string; len: number } | undefined;
			for (const span of fnSpans) {
				if (span.start <= offset && offset <= span.end) {
					const len = span.end - span.start;
					if (!best || len < best.len) best = { name: span.name, len };
				}
			}
			return best?.name;
		};

		for (let i = 0; i < tokens.length; i += 1) {
			const cur = tokens[i]!;
			if (builderNames.has(cur.text) && !inUseStatement(tokens, i)) {
				if (tokens[i - 1]?.text === "fn" && allowedFns.has(cur.text)) {
					continue;
				}
				const owner = enclosingFn(cur.at);
				if (!owner || !allowedFns.has(owner)) {
					hits.push(`${file}:${lineNumberAt(text, cur.at)}: ${cur.text} in ${owner ?? "top-level"}`);
				}
				continue;
			}
			if (i + 3 >= tokens.length) continue;
			if (!inputNames.has(cur.text) || tokens[i + 1]?.text !== ":" || tokens[i + 2]?.text !== ":") continue;
			const next = tokens[i + 3]!;
			if (next.text === "*") {
				hits.push(`${file}:${lineNumberAt(text, cur.at)}: ${cur.text}::*`);
			} else if (next.text === "{") {
				let depth = 1;
				for (let j = i + 4; j < tokens.length && depth > 0; j += 1) {
					const t = tokens[j]!.text;
					if (t === "{") depth += 1;
					else if (t === "}") depth -= 1;
					else if (t === "Answer" || t === "*") {
						hits.push(`${file}:${lineNumberAt(text, tokens[j]!.at)}: ${cur.text}::{..., ${t}}`);
					}
				}
			} else if (next.text === "Answer") {
				if (inUseStatement(tokens, i)) {
					hits.push(`${file}:${lineNumberAt(text, cur.at)}: use ${cur.text}::Answer`);
				} else {
					const owner = enclosingFn(cur.at);
					if (!owner || !allowedFns.has(owner)) {
						hits.push(`${file}:${lineNumberAt(text, cur.at)}: ${cur.text}::Answer in ${owner ?? "top-level"}`);
					}
				}
			}
		}
	}
	return hits;
}

describe("composer Send never constructs ChatInput::Answer", () => {
	it("catches disallowed ChatInput::Answer constructions, core answer builders, imports, and multi-hop/cross-file aliases while allowing explicit answer paths", () => {
		const singleFile = [
			"use gs_core::messages::input_events::ChatInput::Answer;",
			"use gs_core::messages::input_events::ChatInput::{Text, Answer};",
			"use gs_core::messages::input_events::ChatInput::*;",
			"use gs_core::messages::input_events::ChatInput as WireInput;",
			"use gs_core::messages::input_events::{About, ChatInput as BracedWire};",
			"use gs_core::{other::{A, B}, messages::{input_events::{About, ChatInput as NestedWire}}};",
			"use gs_core::session::question_core::{question_answer_input as wire_answer, question_skip_input};",
			"use crate::records::lesson_panels::build_skip_input as skip_wire;",
			"type TurnWire = WireInput;",
			"type DeepWire = TurnWire;",
			"fn learner_message_input() { let _ = ChatInput::Answer { tool_call_id: s, answer: a, attachments: None }; let _ = skip_wire(q); }",
			"fn learner_message_input_braced() { let _ = BracedWire::Answer { tool_call_id: s, answer: a, attachments: None }; }",
			"fn learner_message_input_nested() { let _ = NestedWire::Answer { tool_call_id: s, answer: a, attachments: None }; }",
			"fn submit_box() { let _ = gs_core::messages::input_events::ChatInput::Answer { tool_call_id: s, answer: a, attachments: None }; }",
			"fn send_line() { let _ = WireInput::Answer { tool_call_id: s, answer: a, attachments: None }; }",
			"fn send_hop2() { let _ = TurnWire::Answer { tool_call_id: s, answer: a, attachments: None }; }",
			"fn send_hop3() { let _ = DeepWire::Answer { tool_call_id: s, answer: a, attachments: None }; }",
			"fn send_builder() { let _ = wire_answer(id, None, a); let _ = question_skip_input(id, None, k, q); }",
			"const BAD: ChatInput = ChatInput::Answer { tool_call_id: s, answer: a, attachments: None };",
			"fn submit_answer() { fn nested_bad() { let _ = ChatInput::Answer { tool_call_id: s, answer: a, attachments: None }; } }",
			"fn send_review_answer() { let _ = ChatInput::Answer { tool_call_id: s, answer: a, attachments: None }; }",
			"fn submit_answer() { let _ = wire_answer(id, None, a); }",
			"fn send_dont_know() { let _ = ChatInput::Answer { tool_call_id: s, answer: a, attachments: None }; }",
			"fn build_skip_input() { let _ = question_skip_input(id, None, k, q); }",
			"fn send_skip_question() { let _ = build_skip_input(q); }",
			'fn ok_text() { let _ = ChatInput::Text { text: s, attachments: None, about: None }; let _ = Answer::Picked(0); let _ = "ChatInput::Answer"; }',
			"fn ok_cast() { let _ = ChatInput as NotAnAlias; let _ = NotAnAlias::Answer; }",
			"// ChatInput::Answer in a comment",
			"#[cfg(test)] fn test_ok() { let _ = ChatInput::Answer { tool_call_id: s, answer: a, attachments: None }; }",
		].join("\n");
		const allowed = new Map<string, ReadonlySet<string>>([["single.rs", new Set(["submit_answer", "send_dont_know", "build_skip_input", "send_skip_question"])]]);
		assert.deepEqual(forbiddenAnswerViolations([{ file: "single.rs", text: singleFile }], allowed), [
			"single.rs:1: use ChatInput::Answer",
			"single.rs:2: ChatInput::{..., Answer}",
			"single.rs:3: ChatInput::*",
			"single.rs:11: ChatInput::Answer in learner_message_input",
			"single.rs:11: skip_wire in learner_message_input",
			"single.rs:12: BracedWire::Answer in learner_message_input_braced",
			"single.rs:13: NestedWire::Answer in learner_message_input_nested",
			"single.rs:14: ChatInput::Answer in submit_box",
			"single.rs:15: WireInput::Answer in send_line",
			"single.rs:16: TurnWire::Answer in send_hop2",
			"single.rs:17: DeepWire::Answer in send_hop3",
			"single.rs:18: wire_answer in send_builder",
			"single.rs:18: question_skip_input in send_builder",
			"single.rs:19: ChatInput::Answer in top-level",
			"single.rs:20: ChatInput::Answer in nested_bad",
			"single.rs:21: ChatInput::Answer in send_review_answer",
		]);

		const crossFiles: SourceFile[] = [
			{
				file: "reexport.rs",
				text: [
					"pub use gs_core::messages::input_events::ChatInput as SharedWire;",
					"pub(crate) type SharedType = gs_core::messages::input_events::ChatInput;",
					"pub use gs_core::session::question_core::question_answer_input as shared_answer;",
				].join("\n"),
			},
			{
				file: "hop.rs",
				text: [
					"pub use crate::reexport::SharedWire as HopWire;",
					"pub(crate) type HopType = crate::reexport::SharedType;",
					"pub use crate::reexport::shared_answer as hop_answer;",
				].join("\n"),
			},
			{
				file: "caller.rs",
				text: [
					"fn bad_cross_use() { let _ = SharedWire::Answer { tool_call_id: s, answer: a, attachments: None }; }",
					"fn bad_cross_type() { let _ = SharedType::Answer { tool_call_id: s, answer: a, attachments: None }; }",
					"fn bad_cross_hop_use() { let _ = HopWire::Answer { tool_call_id: s, answer: a, attachments: None }; }",
					"fn bad_cross_hop_type() { let _ = HopType::Answer { tool_call_id: s, answer: a, attachments: None }; }",
					"use crate::reexport::SharedWire::Answer;",
					"fn bad_cross_builder() { let _ = hop_answer(id, None, a); }",
					"fn ok_cross_text() { let _ = HopWire::Text { text: s, attachments: None, about: None }; }",
				].join("\n"),
			},
		];
		assert.deepEqual(forbiddenAnswerViolations(crossFiles, new Map()), [
			"caller.rs:1: SharedWire::Answer in bad_cross_use",
			"caller.rs:2: SharedType::Answer in bad_cross_type",
			"caller.rs:3: HopWire::Answer in bad_cross_hop_use",
			"caller.rs:4: HopType::Answer in bad_cross_hop_type",
			"caller.rs:5: use SharedWire::Answer",
			"caller.rs:6: hop_answer in bad_cross_builder",
		]);
	});

	it("forbids ChatInput::Answer outside the explicit question-card submission functions in crates/app/src", () => {
		const appFiles = appSources().filter((s) => s.file.startsWith(APP_SRC_DIR));
		const sources = new Map(appFiles.map((s) => [s.file, s]));
		const hits = forbiddenAnswerViolations(appFiles, ALLOWED_ANSWER_FNS).map(
			(hit) => `${hit} is forbidden; only explicit question-card submit, dont-know, and skip functions may build ChatInput::Answer`,
		);
		for (const [file, names] of [...ALLOWED_ANSWER_FNS, ...GUARDED_COMPOSER_FNS]) {
			const src = sources.get(file);
			assert.ok(src, `expected file missing: ${file}`);
			const found = new Set(rustFunctions(rustTokens(src.text, src.code)).map((fn) => fn.name));
			for (const name of names) {
				assert.ok(found.has(name), `expected function ${name} missing in ${file}`);
			}
		}
		assert.deepEqual(hits, [], hits.join("\n"));
	});
});
