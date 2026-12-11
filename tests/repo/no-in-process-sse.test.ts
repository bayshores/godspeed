/**
 * Production Rust code streams live turns in-process through typed `TurnStreamEvent` channels
 * (`crates/engine/src/turn/ui_stream.rs`), never by framing or parsing HTTP SSE text
 * (such as "data: [DONE]", an SSE line parser, or an SSE frame helper). Comments and `#[cfg(test)]`
 * items are ignored.
 */
import assert from "node:assert/strict";
import { describe, it } from "node:test";
import { appCodeWithStrings, appSources, readAppCode } from "./rust-source.ts";

const SSE_DONE_FRAME = /data:\s*\[DONE\]/g;
const SSE_IDENT = /\b(?:parse_sse_line|sse_frame)\b/g;

/** Finds in-process SSE framing literals or parser/formatter identifiers in production Rust code. */
function findInProcessSse(text: string, code = readAppCode(text).code): { line: number; snippet: string }[] {
	const lines = text.split("\n");
	const lineNumbers = new Set<number>();
	const record = (index: number) => lineNumbers.add(code.slice(0, index).split("\n").length);

	const withStrings = appCodeWithStrings(text, code);
	for (const match of withStrings.matchAll(SSE_DONE_FRAME)) {
		record(match.index);
	}
	for (const match of code.matchAll(SSE_IDENT)) {
		record(match.index);
	}
	return [...lineNumbers]
		.sort((a, b) => a - b)
		.map((line) => ({ line, snippet: (lines[line - 1] ?? "").trim() }));
}

describe("no in-process SSE framing in crates/", () => {
	it("contains no data: [DONE] literals, parse_sse_line, or sse_frame in production Rust code", () => {
		const sources = appSources();
		assert.ok(sources.length > 400, "found too few Rust files; the reader is broken");
		const violations: string[] = [];
		for (const { file, text, code } of sources) {
			for (const hit of findInProcessSse(text, code)) {
				violations.push(`${file}:${hit.line} ${hit.snippet}`);
			}
		}
		assert.deepEqual(
			violations,
			[],
			`In-process SSE framing found in production Rust code. Stream typed TurnStreamEvent values instead:\n${violations.join("\n")}`,
		);
	});

	it("catches SSE done strings, parse_sse_line, and sse_frame while ignoring comments and tests", () => {
		const bad = [
			'const DONE_FRAME: &str = "data: [DONE]\\n\\n";',
			'const RAW_DONE: &str = r#"data: [DONE]"#;',
			"use crate::records::lesson::parse_sse_line;",
			"fn parse_sse_line(frame: &str) -> Option<String> { None }",
			"fn emit(ev: &Event) { let _ = ev.sse_frame(); }",
			"fn wrap(ev: &Event) { let _ = sse_frame(ev); }",
		].join("\n");
		assert.deepEqual(
			findInProcessSse(bad).map((h) => h.line),
			[1, 2, 3, 4, 5, 6],
		);

		const clean = [
			"// data: [DONE] and parse_sse_line and sse_frame in a line comment",
			"/* data: [DONE] parse_sse_line sse_frame */",
			'const NOTE: &str = "parse_sse_line and sse_frame";',
			"fn done() -> TurnStreamEvent { TurnStreamEvent::Done }",
			"#[cfg(test)]",
			"mod tests {",
			'\tfn t() { let _ = "data: [DONE]\\n\\n"; let _ = parse_sse_line("x"); let _ = ev.sse_frame(); }',
			"}",
		].join("\n");
		assert.deepEqual(findInProcessSse(clean), []);

		const testThenProd = [
			"#[cfg(test)]",
			'fn helper() { let _ = "data: [DONE]"; }',
			'fn prod() { let _ = parse_sse_line("x"); }',
		].join("\n");
		assert.deepEqual(
			findInProcessSse(testThenProd).map((h) => h.line),
			[3],
		);
	});
});
