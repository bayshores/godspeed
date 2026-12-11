/**
 * Production Rust code resolves the app's data folder once at startup (`crates/base/src/config.rs`
 * and `crates/app/src/start.rs`) and injects `Paths` (or values built from it, such as
 * `Arc<Protected>`) everywhere else. Calling `Paths::from_env` or reading `LH_DATA_DIR` directly
 * inside library crates disagrees with packaged desktop bundles, where `start::paths` moves
 * `paths.data` to the OS application data folder without setting `LH_DATA_DIR`. Test files and
 * `#[cfg(test)]` blocks are ignored. Tracks multi-hop, out-of-order, and cross-file `use ... as`
 * and plain-path `type` aliases across all production files.
 */
import assert from "node:assert/strict";
import { describe, it } from "node:test";
import { appSources, readAppCode, rustTokens, type RustToken } from "./rust-source.ts";

const ALLOWED_FILES = new Set(["crates/base/src/config.rs", "crates/app/src/start.rs"]);

type SourceEntry = { file: string; text: string; code?: string };

type ParsedFile = {
	file: string;
	text: string;
	tokens: RustToken[];
	useSpans: [number, number][];
	aliases: [source: string, alias: string][];
};

const isIdent = (token: RustToken | undefined) => /^[A-Za-z_]\w*$/.test(token?.text ?? "");

/** Extracts the raw content of a Rust string or byte-string literal token, or undefined for non-strings. */
function stringLiteralValue(text: string): string | undefined {
	if (text.startsWith('"') && text.endsWith('"') && text.length >= 2) return text.slice(1, -1);
	if (text.startsWith('b"') && text.endsWith('"') && text.length >= 3) return text.slice(2, -1);
	const raw = /^b?r(#*)"([\s\S]*)"\1$/.exec(text);
	return raw ? raw[2] : undefined;
}

/** Parses one file's `use ...;` byte spans and every `use ... as` / plain-path `type` alias pair. */
function parseFileAliases(entry: SourceEntry): ParsedFile {
	const code = entry.code ?? readAppCode(entry.text).code;
	const tokens = rustTokens(entry.text, code);
	const useSpans: [number, number][] = [];
	const aliases: [source: string, alias: string][] = [];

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
			aliases.push([segment, tokens[at + 2]!.text]);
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
			if (semi > i + 2) {
				const rhs = tokens.slice(i + 3, semi);
				let plainPath = rhs.length > 0 && isIdent(rhs.at(-1));
				for (let k = 0; plainPath && k < rhs.length; ) {
					if (rhs[k]!.text === ":" && rhs[k + 1]?.text === ":") {
						k += 2;
					} else if (isIdent(rhs[k])) {
						k += 1;
					} else {
						plainPath = false;
					}
				}
				if (plainPath) aliases.push([rhs.at(-1)!.text, alias]);
			}
		}
	}
	return { file: entry.file, text: entry.text, tokens, useSpans, aliases };
}

/** Propagates `Paths` aliases to a fixed point across all parsed files, then reports `Paths::from_env` and `"LH_DATA_DIR"` hits in files not in `allowed`. */
function findPathsFromEnvAcross(files: readonly SourceEntry[], allowed: ReadonlySet<string> = new Set()): { file: string; line: number; snippet: string }[] {
	const parsed = files.map(parseFileAliases);
	const pathTypes = new Set<string>(["Paths"]);
	let grew = true;
	while (grew) {
		grew = false;
		for (const entry of parsed) {
			for (const [source, alias] of entry.aliases) {
				if (pathTypes.has(source) && !pathTypes.has(alias)) {
					pathTypes.add(alias);
					grew = true;
				}
			}
		}
	}

	const hits: { file: string; line: number; snippet: string }[] = [];
	for (const { file, text, tokens, useSpans } of parsed) {
		if (allowed.has(file)) continue;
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
		for (const line of [...hitLines].sort((a, b) => a - b)) {
			hits.push({ file, line, snippet: (lines[line - 1] ?? "").trim() });
		}
	}
	return hits;
}

describe("no Paths::from_env or LH_DATA_DIR reads outside startup config", () => {
	it("allows Paths::from_env and LH_DATA_DIR only in crates/base/src/config.rs and crates/app/src/start.rs", () => {
		const sources = appSources();
		assert.ok(sources.length > 400, "found too few Rust files; the reader is broken");

		// Confirm the detector still sees the real startup owners so a silent break fails loudly.
		for (const owner of ALLOWED_FILES) {
			const entry = sources.find(({ file }) => file === owner);
			assert.ok(entry, `expected startup owner ${owner} to be scanned`);
			assert.ok(findPathsFromEnvAcross([entry]).length > 0, `expected ${owner} to match Paths::from_env or LH_DATA_DIR`);
		}

		const violations = findPathsFromEnvAcross(sources, ALLOWED_FILES).map((h) => `${h.file}:${h.line} ${h.snippet}`);
		assert.deepEqual(
			violations,
			[],
			`Paths::from_env or LH_DATA_DIR found outside startup config (${[...ALLOWED_FILES].join(", ")}). Inject Paths or values built from App.paths instead:\n${violations.join("\n")}`,
		);
	});

	it("catches direct, qualified, multi-hop, out-of-order, cross-file, and raw-string violations while ignoring comments, other from_env methods, and tests", () => {
		const bad = [
			"use gs_base::config::{self, Paths as AppPaths};",
			"type LateChain = EnvPaths;",
			"type EnvPaths = gs_base::config::Paths;",
			'const DATA_KEY: &str = "LH_DATA_DIR";',
			"fn a() {",
			"\tlet _ = Paths::from_env();",
			"\tlet _ = gs_base::config::Paths::from_env;",
			"\tlet _ = Paths",
			"\t\t::from_env();",
			"\tlet _ = <gs_base::config::Paths>::from_env();",
			"\tlet _ = AppPaths::from_env();",
			"\tlet _ = EnvPaths::from_env();",
			"\tlet _ = LateChain::from_env();",
			'\tlet _ = std::env::var_os("LH_DATA_DIR");',
			'\tlet _ = env_path(r#"LH_DATA_DIR"#);',
			"}",
		].join("\n");
		assert.deepEqual(
			findPathsFromEnvAcross([{ file: "crates/agent/src/bad.rs", text: bad }]).map((h) => h.line),
			[4, 6, 7, 8, 10, 11, 12, 13, 14, 15],
		);

		const crossFile: SourceEntry[] = [
			{
				file: "crates/agent/src/reexport.rs",
				text: ["pub use gs_base::config::Paths as StepOne;", "pub type StepTwo = StepOne;"].join("\n"),
			},
			{
				file: "crates/agent/src/middle.rs",
				text: ["use crate::reexport::StepTwo as StepThree;", "pub type StepFour = StepThree;"].join("\n"),
			},
			{
				file: "crates/agent/src/caller.rs",
				text: [
					"use crate::middle::StepFour as FinalPaths;",
					"fn sneaky() {",
					"\tlet _ = FinalPaths::from_env();",
					"\tlet _ = <FinalPaths>::from_env();",
					"}",
				].join("\n"),
			},
		];
		assert.deepEqual(
			findPathsFromEnvAcross(crossFile).map((h) => `${h.file}:${h.line}`),
			["crates/agent/src/caller.rs:3", "crates/agent/src/caller.rs:4"],
		);

		const clean = [
			'// Paths::from_env() and "LH_DATA_DIR" in a comment',
			"type Wrapped = Option<Paths>;",
			"fn iter<'a>(s: &'a str) -> impl Iterator<Item = &'a str> + use<'a> { std::iter::once(s) }",
			"fn ok(paths: &Paths) {",
			"\tlet _ = gs_pdf::worker::Pdf::from_env(&paths.resources);",
			"\tlet _ = Wrapped::from_env();",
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
		assert.deepEqual(findPathsFromEnvAcross([{ file: "crates/agent/src/clean.rs", text: clean }]), []);

		const testThenProd = [
			"#[cfg(test)]",
			'fn helper() { let _ = Paths::from_env(); let _ = std::env::var("LH_DATA_DIR"); }',
			"fn prod() { let _ = Paths::from_env(); }",
		].join("\n");
		assert.deepEqual(
			findPathsFromEnvAcross([{ file: "crates/agent/src/mixed.rs", text: testThenProd }]).map((h) => h.line),
			[3],
		);
	});
});
