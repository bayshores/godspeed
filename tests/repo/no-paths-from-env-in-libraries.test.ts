/**
 * Production Rust code resolves the app's data folder once at startup (`crates/base/src/config.rs`
 * and `crates/app/src/start.rs`) and injects `Paths` (or values built from it, such as
 * `Arc<Protected>`) everywhere else. Calling `Paths::from_env` or reading `LH_DATA_DIR` directly
 * inside library crates disagrees with packaged desktop bundles, where `start::paths` moves
 * `paths.data` to the OS application data folder without setting `LH_DATA_DIR`. Test files and
 * `#[cfg(test)]` blocks are ignored.
 */
import assert from "node:assert/strict";
import { describe, it } from "node:test";
import { appSources, readAppCode, rustTokens, type RustToken } from "./rust-source.ts";

const ALLOWED_FILES = new Set(["crates/base/src/config.rs", "crates/app/src/start.rs"]);

const isIdent = (token: RustToken | undefined) => /^[A-Za-z_]\w*$/.test(token?.text ?? "");

/** Extracts the raw content of a Rust string or byte-string literal token, or undefined for non-strings. */
function stringLiteralValue(text: string): string | undefined {
	if (text.startsWith('"') && text.endsWith('"') && text.length >= 2) return text.slice(1, -1);
	if (text.startsWith('b"') && text.endsWith('"') && text.length >= 3) return text.slice(2, -1);
	const raw = /^b?r(#*)"([\s\S]*)"\1$/.exec(text);
	return raw ? raw[2] : undefined;
}

/** Collects `Paths` aliases from `use` statements and `type` aliases, plus byte ranges of `use ...;` statements. */
function scanPathAliases(tokens: RustToken[]): { pathTypes: Set<string>; useSpans: [number, number][] } {
	const pathTypes = new Set<string>(["Paths"]);
	const useSpans: [number, number][] = [];

	const walkUseTree = (at: number): number => {
		if (tokens[at]?.text === "{") {
			for (at++; at < tokens.length && tokens[at]!.text !== "}" && tokens[at]!.text !== ";"; ) {
				at = walkUseTree(at);
				if (tokens[at]?.text === ",") at++;
			}
			return tokens[at]?.text === "}" ? at + 1 : at;
		}
		if (!isIdent(tokens[at])) return at + 1;
		const segment = tokens[at]!.text;
		if (tokens[at + 1]?.text === ":" && tokens[at + 2]?.text === ":") return walkUseTree(at + 3);
		if (tokens[at + 1]?.text === "as" && isIdent(tokens[at + 2])) {
			if (segment === "Paths") pathTypes.add(tokens[at + 2]!.text);
			return at + 3;
		}
		return at + 1;
	};

	for (let i = 0; i < tokens.length; i++) {
		if (tokens[i]!.text === "use" && tokens[i + 1]?.text !== "<") {
			const start = tokens[i]!.at;
			let at = i + 1;
			if (tokens[at]?.text === ":" && tokens[at + 1]?.text === ":") at += 2;
			const end = walkUseTree(at);
			const semi = tokens.findIndex((token, k) => k >= end && token.text === ";");
			const stop = semi >= 0 ? semi : Math.min(end, tokens.length - 1);
			useSpans.push([start, tokens[stop]!.at + tokens[stop]!.text.length]);
			i = stop;
			continue;
		}
		if (tokens[i]!.text === "type" && isIdent(tokens[i + 1]) && tokens[i + 2]?.text === "=") {
			const alias = tokens[i + 1]!.text;
			const semi = tokens.findIndex((token, k) => k > i + 2 && token.text === ";");
			if (semi > i + 2 && pathTypes.has(tokens[semi - 1]!.text)) pathTypes.add(alias);
		}
	}
	return { pathTypes, useSpans };
}

/** Finds `Paths::from_env` calls/references (including aliases and qualified `<Paths>::from_env`) and `"LH_DATA_DIR"` literals in production Rust code. */
function findPathsFromEnv(text: string, code = readAppCode(text).code): { line: number; snippet: string }[] {
	const tokens = rustTokens(text, code);
	const { pathTypes, useSpans } = scanPathAliases(tokens);
	const inUse = (at: number) => useSpans.some(([from, to]) => at >= from && at < to);
	const lines = text.split("\n");
	const hitLines = new Set<number>();
	const record = (offset: number) => hitLines.add(text.slice(0, offset).split("\n").length);

	for (let i = 0; i < tokens.length; i++) {
		const token = tokens[i]!;
		if (inUse(token.at)) continue;

		if (stringLiteralValue(token.text) === "LH_DATA_DIR") {
			record(token.at);
			continue;
		}

		const isPathType = pathTypes.has(token.text) || (token.text === ">" && pathTypes.has(tokens[i - 1]?.text ?? ""));
		if (isPathType && tokens[i + 1]?.text === ":" && tokens[i + 2]?.text === ":" && tokens[i + 3]?.text === "from_env") {
			record(token.at);
			i += 3;
		}
	}
	return [...hitLines]
		.sort((a, b) => a - b)
		.map((line) => ({ line, snippet: (lines[line - 1] ?? "").trim() }));
}

describe("no Paths::from_env or LH_DATA_DIR reads outside startup config", () => {
	it("allows Paths::from_env and LH_DATA_DIR only in crates/base/src/config.rs and crates/app/src/start.rs", () => {
		const sources = appSources();
		assert.ok(sources.length > 400, "found too few Rust files; the reader is broken");

		// Confirm the detector still sees the real startup owners so a silent regex break fails loudly.
		for (const owner of ALLOWED_FILES) {
			const entry = sources.find(({ file }) => file === owner);
			assert.ok(entry, `expected startup owner ${owner} to be scanned`);
			assert.ok(findPathsFromEnv(entry.text, entry.code).length > 0, `expected ${owner} to match Paths::from_env or LH_DATA_DIR`);
		}

		const violations: string[] = [];
		for (const { file, text, code } of sources) {
			if (ALLOWED_FILES.has(file)) continue;
			for (const hit of findPathsFromEnv(text, code)) {
				violations.push(`${file}:${hit.line} ${hit.snippet}`);
			}
		}
		assert.deepEqual(
			violations,
			[],
			`Paths::from_env or LH_DATA_DIR found outside startup config (${[...ALLOWED_FILES].join(", ")}). Inject Paths or values built from App.paths instead:\n${violations.join("\n")}`,
		);
	});

	it("catches direct, qualified, aliased, and raw-string violations while ignoring comments, other from_env methods, and tests", () => {
		const bad = [
			"use gs_base::config::{self, Paths as AppPaths};",
			"type EnvPaths = gs_base::config::Paths;",
			"const DATA_KEY: &str = \"LH_DATA_DIR\";",
			"fn a() {",
			"\tlet _ = Paths::from_env();",
			"\tlet _ = gs_base::config::Paths::from_env;",
			"\tlet _ = Paths",
			"\t\t::from_env();",
			"\tlet _ = <gs_base::config::Paths>::from_env();",
			"\tlet _ = AppPaths::from_env();",
			"\tlet _ = EnvPaths::from_env();",
			'\tlet _ = std::env::var_os("LH_DATA_DIR");',
			'\tlet _ = env_path(r#"LH_DATA_DIR"#);',
			"}",
		].join("\n");
		assert.deepEqual(
			findPathsFromEnv(bad).map((h) => h.line),
			[3, 5, 6, 7, 9, 10, 11, 12, 13],
		);

		const clean = [
			'// Paths::from_env() and "LH_DATA_DIR" in a comment',
			"fn iter<'a>(s: &'a str) -> impl Iterator<Item = &'a str> + use<'a> { std::iter::once(s) }",
			"fn ok(paths: &Paths) {",
			"\tlet _ = gs_pdf::worker::Pdf::from_env(&paths.resources);",
			'\tlet _ = std::env::var_os("PATH");',
			"}",
			"#[cfg(test)]",
			"mod tests {",
			"\tfn t() {",
			"\t\tlet _ = Paths::from_env();",
			'\t\tlet _ = std::env::var("LH_DATA_DIR");',
			"\t}",
			"}",
		].join("\n");
		assert.deepEqual(findPathsFromEnv(clean), []);

		const testThenProd = [
			"#[cfg(test)]",
			'fn helper() { let _ = Paths::from_env(); let _ = std::env::var("LH_DATA_DIR"); }',
			"fn prod() { let _ = Paths::from_env(); }",
		].join("\n");
		assert.deepEqual(
			findPathsFromEnv(testThenProd).map((h) => h.line),
			[3],
		);
	});
});
