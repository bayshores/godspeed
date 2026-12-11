/**
 * Production Rust code resolves real paths through crates/base/src/fsx.rs (`real_path`,
 * `try_real_path`, `real_path_async`, `is_path_inside_folder`), never by calling
 * `std::fs::canonicalize`, `tokio::fs::canonicalize`, or `.canonicalize()` directly.
 * Centralizing canonicalization keeps Windows long-path prefix stripping (`without_long_prefix`)
 * and symlink containment consistent everywhere. Test files and `#[cfg(test)]` blocks are ignored.
 */
import assert from "node:assert/strict";
import { describe, it } from "node:test";
import { appSources, readAppCode } from "./rust-source.ts";

const OWNER = "crates/base/src/fsx.rs";

const DIRECT_CANONICALIZE = /(?:::|\.)\s*canonicalize\b|\bcanonicalize\s*\(/g;
const USE_STATEMENT = /\buse(?!\s*<)\s+[^;]*;/g;

/** Finds direct `canonicalize` calls, method calls, or imports in production Rust code (comments, strings, and test cfg items excluded). */
function findRawCanonicalize(text: string, code = readAppCode(text).code): { line: number; snippet: string }[] {
	const lines = text.split("\n");
	const lineNumbers = new Set<number>();
	const record = (index: number) => lineNumbers.add(code.slice(0, index).split("\n").length);

	for (const match of code.matchAll(DIRECT_CANONICALIZE)) {
		record(match.index);
	}
	for (const stmt of code.matchAll(USE_STATEMENT)) {
		for (const hit of stmt[0].matchAll(/\bcanonicalize\b/g)) {
			record(stmt.index + hit.index);
		}
	}
	return [...lineNumbers]
		.sort((a, b) => a - b)
		.map((line) => ({ line, snippet: (lines[line - 1] ?? "").trim() }));
}

describe("no raw canonicalize outside gs_base::fsx", () => {
	it("routes every production canonicalize call through crates/base/src/fsx.rs", () => {
		const sources = appSources();
		assert.ok(sources.length > 400, "found too few Rust files; the reader is broken");
		const violations: string[] = [];
		for (const { file, text, code } of sources) {
			if (file === OWNER) continue;
			for (const hit of findRawCanonicalize(text, code)) {
				violations.push(`${file}:${hit.line} ${hit.snippet}`);
			}
		}
		assert.deepEqual(
			violations,
			[],
			`Raw canonicalize found outside ${OWNER}. Use gs_base::fsx::real_path, try_real_path, real_path_async, or is_path_inside_folder instead:\n${violations.join("\n")}`,
		);
	});

	it("catches std, tokio, method, function-pointer, bare, and nested-use canonicalize while ignoring comments, strings, and tests", () => {
		const bad = [
			"use std::{io::{self}, fs::{self, canonicalize}};",
			"use tokio::fs::canonicalize as real_async;",
			"fn a(p: &Path) {",
			"\tlet _ = std::fs::canonicalize(p);",
			"\tlet _ = tokio::fs::canonicalize(p);",
			"\tlet _ = p",
			"\t\t.canonicalize();",
			"\tlet _ = Some(p).map(std::fs::canonicalize);",
			"\tlet _ = canonicalize(p);",
			"}",
		].join("\n");
		assert.deepEqual(
			findRawCanonicalize(bad).map((h) => h.line),
			[1, 2, 4, 5, 7, 8, 9],
		);

		const clean = [
			"// std::fs::canonicalize(p) in a comment",
			'const MSG: &str = "tokio::fs::canonicalize(p)";',
			"fn canonicalize_name(p: &Path) -> Option<PathBuf> { gs_base::fsx::real_path(p) }",
			"fn iter<'a>(s: &'a str) -> impl Iterator<Item = &'a str> + use<'a> { let canonicalize = s; std::iter::once(canonicalize) }",
			"#[cfg(test)]",
			"mod tests {",
			"\tfn t(p: &Path) { let _ = std::fs::canonicalize(p); let _ = p.canonicalize(); }",
			"}",
		].join("\n");
		assert.deepEqual(findRawCanonicalize(clean), []);

		const testThenProd = [
			"#[cfg(test)]",
			"fn helper(p: &Path) { let _ = std::fs::canonicalize(p); }",
			"fn prod(p: &Path) { let _ = p.canonicalize(); }",
		].join("\n");
		assert.deepEqual(
			findRawCanonicalize(testThenProd).map((h) => h.line),
			[3],
		);
	});
});
