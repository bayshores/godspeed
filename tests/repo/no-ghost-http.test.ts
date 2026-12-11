/**
 * The services and the app run in one process, so nothing between them speaks HTTP. This keeps the
 * leftovers of the old web server from coming back:
 * 1. In `crates/services/src/` and `crates/app/src/`: no HTTP status numbers as results (`Result<(u16,
 *    ...`, `(u16, Json)`, `Ok((200, ...))`), no `status: u16` field or argument, no `fn status() -> u16`,
 *    and no comparison of a `status` with a status number (`status >= 400`).
 * 2. In `crates/app/src/`: no `.events.emit(`. The services and stores that write a record tell the
 *    window it changed.
 * 3. In `crates/app/src/records/`: no `async fn` whose every `.await` waits on one `spawn_blocking`.
 *    `bridge::run` already runs the work on a task, so such a wrapper hops twice. Write it as a plain
 *    function and call it through `bridge::read`.
 * Comments, strings and `#[cfg(test)]` items are ignored. In-process SSE is `no-in-process-sse.test.ts`'s.
 */
import assert from "node:assert/strict";
import { describe, it } from "node:test";
import { appSources, closing, readAppCode } from "./rust-source.ts";

const STATUS_RESULTS = [
	/\bResult\s*<\s*\(\s*u16\s*,/g,
	/\(\s*u16\s*,\s*Json\s*\)/g,
	/\bOk\s*\(\s*\(\s*[1-5]\d\d\s*,/g,
	/\bstatus\s*:\s*u16\b/g,
	/\bfn\s+status\s*\([^)]*\)\s*->\s*u16\b/g,
	/\bstatus\s*(?:>=|<=|==|!=|>|<)\s*[1-5]\d\d\b/g,
];
const EVENTS_EMIT = /\.\s*events\s*\.\s*emit\s*\(/g;

type Hit = { line: number; snippet: string };

function hits(text: string, code: string, at: number[]): Hit[] {
	const lines = text.split("\n");
	const numbers = [...new Set(at.map((index) => code.slice(0, index).split("\n").length))].sort((a, b) => a - b);
	return numbers.map((line) => ({ line, snippet: (lines[line - 1] ?? "").trim() }));
}

/** HTTP status numbers used as in-process results or compared as a `status`. */
function findStatusNumbers(text: string, code = readAppCode(text).code): Hit[] {
	return hits(
		text,
		code,
		STATUS_RESULTS.flatMap((pattern) => [...code.matchAll(pattern)].map((match) => match.index)),
	);
}

/** A window-side `.events.emit(` call. */
function findEventsEmit(text: string, code = readAppCode(text).code): Hit[] {
	return hits(
		text,
		code,
		[...code.matchAll(EVENTS_EMIT)].map((match) => match.index),
	);
}

/** `async fn`s whose every `.await` waits on a `spawn_blocking(...)` call (inline or via a local binding). */
function findBlockingWrappers(text: string, code = readAppCode(text).code): Hit[] {
	const found: number[] = [];
	for (const fn of code.matchAll(/\basync\s+fn\s+\w+/g)) {
		let open = fn.index + fn[0].length;
		while (open < code.length && code[open] !== "{" && code[open] !== ";") {
			if ("([".includes(code[open]!)) open = closing(code, open) - 1;
			open++;
		}
		if (code[open] !== "{") continue;
		const body = code.slice(open, closing(code, open));
		const awaits = [...body.matchAll(/\.\s*await\b/g)].length;
		let blocking = 0;
		const handles = new Set<string>();
		for (const call of body.matchAll(/\bspawn_blocking\s*\(/g)) {
			const after = closing(body, call.index + call[0].length - 1);
			if (/^\s*\.\s*await\b/.test(body.slice(after))) {
				blocking++;
				continue;
			}
			const before = body.slice(0, call.index);
			const bound = /\blet\s+(?:mut\s+)?([A-Za-z_]\w*)(?:\s*:[^=;{}]+)?\s*=\s*(?:[A-Za-z_]\w*\s*::\s*)*$/.exec(before);
			if (bound) handles.add(bound[1]!);
		}
		for (const handle of handles) {
			blocking += [...body.matchAll(new RegExp(`\\b${handle}\\s*\\.\\s*await\\b`, "g"))].length;
		}
		if (blocking > 0 && blocking === awaits) found.push(fn.index);
	}
	return hits(text, code, found);
}

describe("no ghost HTTP between the services and the app", () => {
	it("has no status numbers, window-side emits or double-hop blocking wrappers in production Rust code", () => {
		const sources = appSources();
		assert.ok(sources.length > 400, "found too few Rust files; the reader is broken");
		const violations: string[] = [];
		for (const { file, text, code } of sources) {
			const inServicesOrApp = file.startsWith("crates/services/src/") || file.startsWith("crates/app/src/");
			const found = [
				...(inServicesOrApp ? findStatusNumbers(text, code).map((hit) => ({ ...hit, why: "HTTP status number" })) : []),
				...(file.startsWith("crates/app/src/") ? findEventsEmit(text, code).map((hit) => ({ ...hit, why: "the app emits an event; the writing service should" })) : []),
				...(file.startsWith("crates/app/src/records/") ? findBlockingWrappers(text, code).map((hit) => ({ ...hit, why: "async wrapper around spawn_blocking; make it a plain fn for bridge::read" })) : []),
			];
			for (const hit of found) violations.push(`${file}:${hit.line} (${hit.why}) ${hit.snippet}`);
		}
		assert.deepEqual(violations, [], `Ghost HTTP found between the services and the app:\n${violations.join("\n")}`);
	});

	it("catches status results, status fields and status comparisons, and ignores comments, strings and tests", () => {
		const bad = [
			"pub fn put(app: &App) -> Result<(u16, Json), String> { todo!() }",
			"fn inherited() -> Option<Result<(u16, Json), String>> { None }",
			"fn ok() -> Outcome { Ok((200, json!({}))) }",
			"pub struct Failure { pub status: u16, pub code: String }",
			"fn fail(status: u16, code: &str) {}",
			"impl LoginError { pub fn status(&self) -> u16 { 409 } }",
			"fn shim(status: Status) { if status >= 400 { return; } }",
			"fn wake(status: Status) { if status == 403 || status == 409 {} }",
		].join("\n");
		assert.deepEqual(
			findStatusNumbers(bad).map((hit) => hit.line),
			[1, 2, 3, 4, 5, 6, 7, 8],
		);

		const clean = [
			"// Result<(u16, Json), String> and status >= 400 and pub status: u16",
			'const WORDS: &str = "status: u16 and status >= 400";',
			"fn code(failure: &SpaceFailure) -> &str { &failure.code }",
			'fn http(response: &Response) -> bool { response.status().is_success() && response.status().as_u16() != 0 }',
			"fn width(px: u16, line: u16) -> u16 { px + line }",
			"fn ok() -> Outcome<Json> { Ok(json!({})) }",
			"#[cfg(test)]",
			"mod tests {",
			"\tfn t(status: u16) { if status >= 400 {} let _ = Ok::<_, ()>((200, 1)); }",
			"}",
		].join("\n");
		assert.deepEqual(findStatusNumbers(clean), []);
	});

	it("catches a window-side emit and leaves tests and comments alone", () => {
		const bad = ["fn changed(app: &App) {", "\tapp.events.emit(EventKind::RecordChanged, json!({}));", "\tself.app.events .emit(EventKind::FilesAdded, json!({}));", "}"].join("\n");
		assert.deepEqual(
			findEventsEmit(bad).map((hit) => hit.line),
			[2, 3],
		);
		const clean = [
			"// app.events.emit(EventKind::RecordChanged, json!({}))",
			"fn listen(app: &App) { let _ = app.events.subscribe(); }",
			"#[cfg(test)]",
			"fn fire(app: &App) { app.events.emit(EventKind::RecordChanged, json!({})); }",
		].join("\n");
		assert.deepEqual(findEventsEmit(clean), []);
	});

	it("catches async fns that only await spawn_blocking, and keeps async work and plain fns", () => {
		const bad = [
			"pub(crate) async fn read(app: Arc<App>) -> Result<View, String> {",
			'\tlet raw = tasks::spawn_blocking("read", move || view(&app)).await.map_err(|e| e.to_string())?;',
			"\tOk(parse(&raw))",
			"}",
			"async fn two(app: Arc<App>) -> Result<(), String> {",
			'\tgs_base::tasks::spawn_blocking("a", move || a()).await.map_err(|e| e.to_string())?;',
			'\tgs_base::tasks::spawn_blocking("b", move || b()).await.map_err(|e| e.to_string())',
			"}",
			"pub(crate) async fn bound(app: Arc<App>) -> Result<View, String> {",
			'\tlet task = tasks::spawn_blocking("read", move || view(&app));',
			"\ttask.await.map_err(|e| e.to_string())",
			"}",
		].join("\n");
		assert.deepEqual(
			findBlockingWrappers(bad).map((hit) => hit.line),
			[1, 5, 9],
		);
		const clean = [
			"pub(crate) fn read(app: &App) -> View { parse(&view(app)) }",
			"pub(crate) async fn mixed(app: Arc<App>) -> Result<Done, String> {",
			"\tlet start = typed(&app).await?;",
			'\ttasks::spawn_blocking("create", move || create(&app, start)).await.map_err(|e| e.to_string())?',
			"}",
			"pub(crate) async fn bound_mixed(app: Arc<App>) -> Result<(), String> {",
			'\tlet task = tasks::spawn_blocking("a", move || a(&app));',
			"\tother(&app).await?;",
			"\ttask.await.map_err(|e| e.to_string())",
			"}",
			"pub(crate) async fn listed(app: Arc<App>) -> Vec<Row> { rows(listed_plugins(&app).await) }",
			"pub(crate) async fn batch(app: Arc<App>) { let task = tasks::spawn_blocking(\"x\", move || x(&app)); join(task, other()).await; }",
			"#[cfg(test)]",
			'async fn helper() { tasks::spawn_blocking("t", || ()).await.unwrap(); }',
		].join("\n");
		assert.deepEqual(findBlockingWrappers(clean), []);
	});
});
