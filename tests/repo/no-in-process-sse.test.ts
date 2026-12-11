/**
 * Production Rust code streams live turns in-process through typed `TurnStreamEvent` channels
 * (`crates/engine/src/turn/ui_stream.rs`), never by framing or parsing HTTP SSE text
 * (such as "data: [DONE]", SSE data-line framing/prefix parsing, "text/event-stream", an SSE line
 * parser, or an SSE frame helper). Comments and `#[cfg(test)]` items are ignored.
 */
import assert from "node:assert/strict";
import { describe, it } from "node:test";
import { appCodeWithStrings, appSources, readAppCode, topLevelItems } from "./rust-source.ts";

const UI_STREAM_FILE = "crates/engine/src/turn/ui_stream.rs";

const SSE_DONE_FRAME = /data:\s*\[DONE\]/g;
const SSE_DATA_FRAME = /"data: |data:[^\n"]*(?:\\n\\n|\n\n)/g;
const SSE_PREFIX_PARSE = /\b(?:strip_prefix|starts_with)\s*\(\s*(?:b?r#*)?"data:/g;
const SSE_MIME = /text\/event-stream/gi;
const SSE_IDENT = /\b(?:parse_sse_line|sse_frame)\b/g;

/** Finds in-process SSE framing/parsing strings or helpers in production Rust code. */
function findInProcessSse(text: string, code = readAppCode(text).code): { line: number; snippet: string }[] {
	const lines = text.split("\n");
	const lineNumbers = new Set<number>();
	const record = (index: number) => lineNumbers.add(code.slice(0, index).split("\n").length);

	const withStrings = appCodeWithStrings(text, code);
	for (const pattern of [SSE_DONE_FRAME, SSE_DATA_FRAME, SSE_PREFIX_PARSE, SSE_MIME]) {
		for (const match of withStrings.matchAll(pattern)) {
			record(match.index);
		}
	}
	for (const match of code.matchAll(SSE_IDENT)) {
		record(match.index);
	}
	return [...lineNumbers]
		.sort((a, b) => a - b)
		.map((line) => ({ line, snippet: (lines[line - 1] ?? "").trim() }));
}

/** Verifies `TurnHandle::subscribe` returns `UnboundedReceiver<TurnStreamEvent>`, never `String`. */
function turnHandleSubscribeViolation(code: string): string | null {
	const impls = topLevelItems(code).filter(
		(item) => item.kind === "impl" && /\bTurnHandle\b/.test(item.name) && !/\bfor\b/.test(item.name),
	);
	const signatures: string[] = [];
	for (const block of impls) {
		for (const match of block.text.matchAll(/\bpub\s+fn\s+subscribe\s*\([^)]*\)\s*->\s*([^{;]+)/g)) {
			signatures.push(match[1]!.replace(/\s+/g, " ").trim());
		}
	}
	if (signatures.length === 0) {
		return "TurnHandle::subscribe signature not found";
	}
	const bad = signatures.filter((ret) => !/\bUnboundedReceiver\s*<\s*TurnStreamEvent\s*>/.test(ret) || /\bString\b/.test(ret));
	return bad.length > 0 ? `TurnHandle::subscribe must return UnboundedReceiver<TurnStreamEvent>, found: ${bad.join(", ")}` : null;
}

describe("no in-process SSE framing in crates/", () => {
	it("contains no SSE framing/parsing literals or helpers in production Rust code and keeps TurnHandle::subscribe typed", () => {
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

		const uiStream = sources.find((source) => source.file === UI_STREAM_FILE);
		assert.ok(uiStream, `${UI_STREAM_FILE} missing from appSources()`);
		assert.equal(turnHandleSubscribeViolation(uiStream.code), null);
	});

	it("catches SSE done/frame/prefix/MIME strings, helpers, and untyped TurnHandle::subscribe while ignoring comments, data URIs, CSP, and tests", () => {
		const bad = [
			'const DONE_FRAME: &str = "data: [DONE]\\n\\n";',
			'const RAW_DONE: &str = r#"data: [DONE]"#;',
			'fn f(s: &str) -> String { format!("data: {s}\\n\\n") }',
			'fn g(s: &str) -> String { format!("event: msg\\ndata:{s}\\n\\n") }',
			'fn h(line: &str) -> Option<&str> { line.trim().strip_prefix("data:") }',
			'fn i(line: &str) -> bool { line.starts_with(r#"data:"#) }',
			'const CT: &str = "text/event-stream";',
			"use crate::records::lesson::parse_sse_line;",
			"fn parse_sse_line(frame: &str) -> Option<String> { None }",
			"fn emit(ev: &Event) { let _ = ev.sse_frame(); }",
			"fn wrap(ev: &Event) { let _ = sse_frame(ev); }",
		].join("\n");
		assert.deepEqual(
			findInProcessSse(bad).map((h) => h.line),
			[1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11],
		);

		const clean = [
			'// data: [DONE], "data: {}\\n\\n", strip_prefix("data:"), text/event-stream, parse_sse_line, sse_frame',
			'/* data: [DONE] "data: " text/event-stream parse_sse_line sse_frame */',
			'const URI: &str = "data:image/png;base64,iVBORw0KGgo=";',
			'fn img(mime: &str, b64: &str) -> String { format!("data:{mime};base64,{b64}") }',
			'fn csp(own: &str) -> String { format!("img-src {own} data: blob:") }',
			'const NOTE: &str = "parse_sse_line and sse_frame";',
			"fn done() -> TurnStreamEvent { TurnStreamEvent::Done }",
			"#[cfg(test)]",
			"mod tests {",
			'\tfn t() { let _ = "data: [DONE]\\n\\n"; let _ = format!("data: {}\\n\\n", 1); let _ = "".strip_prefix("data:"); let _ = "text/event-stream"; let _ = parse_sse_line("x"); let _ = ev.sse_frame(); }',
			"}",
		].join("\n");
		assert.deepEqual(findInProcessSse(clean), []);

		const testThenProd = [
			"#[cfg(test)]",
			'fn helper() { let _ = "data: [DONE]"; }',
			'fn prod(s: &str) { let _ = s.strip_prefix("data:"); }',
		].join("\n");
		assert.deepEqual(
			findInProcessSse(testThenProd).map((h) => h.line),
			[3],
		);

		const goodSubscribe = "impl TurnHandle { pub fn subscribe(&self) -> UnboundedReceiver<TurnStreamEvent> { todo!() } }";
		assert.equal(turnHandleSubscribeViolation(readAppCode(goodSubscribe).code), null);

		const badSubscribe = "impl TurnHandle { pub fn subscribe(&self) -> UnboundedReceiver<String> { todo!() } }";
		assert.match(turnHandleSubscribeViolation(readAppCode(badSubscribe).code) ?? "", /UnboundedReceiver<TurnStreamEvent>/);

		const missingSubscribe = "impl TurnHandle { pub fn abort(&self) {} }";
		assert.match(turnHandleSubscribeViolation(readAppCode(missingSubscribe).code) ?? "", /not found/);
	});
});
