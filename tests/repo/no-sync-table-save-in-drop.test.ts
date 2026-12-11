/**
 * In production code under `crates/search/src/`:
 * - Only `TableStore::save_table` in `crates/search/src/index.rs` may call or reference `table::save`.
 * - Every call to `save_table` must run inside `spawn_blocking(...)` and never inside `Drop::drop`.
 *
 * Together those two rules ensure no `Drop` implementation or helper writes tables synchronously
 * on a Tokio worker thread or bypasses the table's async writer lock.
 */
import assert from "node:assert/strict";
import { describe, it } from "node:test";
import { appSources, readAppCode, rustFunctions, rustTokens, topLevelItems, type RustToken } from "./rust-source.ts";

const SEARCH_SRC = "crates/search/src/";
const INDEX_FILE = "crates/search/src/index.rs";
const TABLE_FILE = "crates/search/src/table.rs";

type TableImports = {
	/** Module names referring to `crate::table` (always includes `"table"`). */
	modules: Set<string>;
	/** Local function names bound directly to `table::save` (including globs and local `save` in `table.rs`). */
	saves: Set<string>;
	/** Byte ranges `[from, to)` of `use ...;` statements so import paths are not flagged as calls. */
	useSpans: [number, number][];
};

const isIdent = (token: RustToken | undefined) => /^[A-Za-z_]\w*$/.test(token?.text ?? "");

/** Parses every `use` statement in `tokens` (skipping Rust 2024 `use<...>` captures) for `table` aliases and `table::save` imports. */
function scanTableImports(file: string, tokens: RustToken[]): TableImports {
	const modules = new Set<string>(["table"]);
	const saves = new Set<string>();
	if (file === TABLE_FILE) saves.add("save");
	const useSpans: [number, number][] = [];

	const recordLeaf = (prefix: string[], leaf: string, alias?: string) => {
		const bound = alias ?? leaf;
		if (leaf === "table") modules.add(bound);
		else if (leaf === "self" && prefix.at(-1) === "table") modules.add(bound);
		else if ((leaf === "save" || leaf === "*") && prefix.at(-1) === "table") saves.add(leaf === "*" ? "save" : bound);
	};

	const walkTree = (at: number, prefix: string[]): number => {
		if (tokens[at]?.text === "{") {
			for (at++; at < tokens.length && tokens[at]!.text !== "}" && tokens[at]!.text !== ";"; ) {
				at = walkTree(at, prefix);
				if (tokens[at]?.text === ",") at++;
			}
			return tokens[at]?.text === "}" ? at + 1 : at;
		}
		if (tokens[at]?.text === "*") {
			recordLeaf(prefix, "*");
			return at + 1;
		}
		if (!isIdent(tokens[at])) return at + 1;
		const segment = tokens[at]!.text;
		if (tokens[at + 1]?.text === ":" && tokens[at + 2]?.text === ":") {
			return walkTree(at + 3, [...prefix, segment]);
		}
		if (tokens[at + 1]?.text === "as" && isIdent(tokens[at + 2])) {
			recordLeaf(prefix, segment, tokens[at + 2]!.text);
			return at + 3;
		}
		recordLeaf(prefix, segment);
		return at + 1;
	};

	for (let i = 0; i < tokens.length; i++) {
		if (tokens[i]!.text !== "use" || tokens[i + 1]?.text === "<") continue;
		const start = tokens[i]!.at;
		let at = i + 1;
		if (tokens[at]?.text === ":" && tokens[at + 1]?.text === ":") at += 2;
		const end = walkTree(at, []);
		const semi = tokens.findIndex((token, k) => k >= end && token.text === ";");
		const stop = semi >= 0 ? semi : Math.min(end, tokens.length - 1);
		useSpans.push([start, tokens[stop]!.at + tokens[stop]!.text.length]);
		i = stop;
	}
	return { modules, saves, useSpans };
}

/** Byte range `[from, to]` of `TableStore::save_table`'s body in `crates/search/src/index.rs`, if present. */
function allowedSaveTableSpan(file: string, code: string, tokens: RustToken[]): [number, number] | undefined {
	if (file !== INDEX_FILE) return undefined;
	const impls = topLevelItems(code).filter((item) => item.kind === "impl" && /^impl\s+TableStore\b/.test(item.name) && !/\bfor\b/.test(item.name));
	const implRanges = impls.map((item) => {
		const start = code.indexOf(item.text);
		return [start, start + item.text.length] as const;
	});
	const fn = rustFunctions(tokens).find((candidate) => {
		if (candidate.name !== "save_table" || candidate.traitImpl || candidate.free) return false;
		const first = candidate.body[0]!.at;
		const last = candidate.body.at(-1)!.at;
		return implRanges.some(([from, to]) => first >= from && last < to);
	});
	return fn ? [fn.body[0]!.at, fn.body.at(-1)!.at] : undefined;
}

/** Byte ranges `[openParen, closeParen]` of every `spawn_blocking(...)` call in `tokens`. */
function spawnBlockingSpans(tokens: RustToken[]): [number, number][] {
	const spans: [number, number][] = [];
	for (let i = 0; i < tokens.length; i++) {
		if (tokens[i]!.text !== "spawn_blocking" || tokens[i + 1]?.text !== "(") continue;
		let depth = 0;
		for (let j = i + 1; j < tokens.length; j++) {
			if (tokens[j]!.text === "(") depth++;
			else if (tokens[j]!.text === ")" && --depth === 0) {
				spans.push([tokens[i + 1]!.at, tokens[j]!.at]);
				break;
			}
		}
	}
	return spans;
}

/** Byte ranges `[from, to]` of every `fn drop(...)` body inside a trait impl (`impl ... Drop for ...`). */
function traitDropFnSpans(tokens: RustToken[]): [number, number][] {
	return rustFunctions(tokens)
		.filter((fn) => fn.name === "drop" && fn.traitImpl)
		.map((fn) => [fn.body[0]!.at, fn.body.at(-1)!.at]);
}

/**
 * Each disallowed production table save in `file`:
 * - any `table::save` reference/call outside `TableStore::save_table`, and
 * - any `save_table` call/reference outside `spawn_blocking(...)` or inside `Drop::drop`.
 */
function disallowedTableSaves(file: string, text: string, code = readAppCode(text).code): string[] {
	const tokens = rustTokens(text, code);
	const { modules, saves, useSpans } = scanTableImports(file, tokens);
	const allowed = allowedSaveTableSpan(file, code, tokens);
	const blocking = spawnBlockingSpans(tokens);
	const drops = traitDropFnSpans(tokens);
	const inSpans = (spans: [number, number][], at: number) => spans.some(([from, to]) => at >= from && at <= to);
	const inUse = (at: number) => useSpans.some(([from, to]) => at >= from && at < to);
	const inAllowed = (at: number) => allowed !== undefined && at >= allowed[0] && at <= allowed[1];
	const lineAt = (offset: number) => text.slice(0, offset).split("\n").length;
	const found: string[] = [];

	for (let i = 0; i < tokens.length; i++) {
		const token = tokens[i]!;
		if (inUse(token.at)) continue;

		// Any `save_table` call/reference (other than its `fn save_table` definition) must run inside `spawn_blocking(...)` and never inside `Drop::drop`.
		if (token.text === "save_table" && tokens[i - 1]?.text !== "fn") {
			if (inSpans(drops, token.at) || !inSpans(blocking, token.at)) {
				found.push(`${file}:${lineAt(token.at)} save_table`);
			}
			continue;
		}

		if (inAllowed(token.at)) continue;

		// Qualified `<table_mod>::save` (direct call or function-item reference).
		if (
			modules.has(token.text) &&
			tokens[i + 1]?.text === ":" &&
			tokens[i + 2]?.text === ":" &&
			tokens[i + 3]?.text === "save"
		) {
			found.push(`${file}:${lineAt(token.at)} ${token.text}::save`);
			i += 3;
			continue;
		}

		// Local `self::save(` inside `table.rs`.
		if (
			file === TABLE_FILE &&
			token.text === "self" &&
			tokens[i + 1]?.text === ":" &&
			tokens[i + 2]?.text === ":" &&
			tokens[i + 3]?.text === "save" &&
			tokens[i + 4]?.text === "("
		) {
			found.push(`${file}:${lineAt(token.at)} self::save(`);
			i += 3;
			continue;
		}

		// Bare `save(` (in `table.rs`, glob import, or direct/aliased import from `table`).
		const prev = tokens[i - 1]?.text;
		if (saves.has(token.text) && tokens[i + 1]?.text === "(" && prev !== "." && prev !== ":" && prev !== "fn") {
			found.push(`${file}:${lineAt(token.at)} ${token.text}(`);
		}
	}
	return found;
}

describe("only TableStore::save_table (via spawn_blocking) writes tables", () => {
	it("catches table::save outside save_table, sync or Drop save_table calls, aliases, globs, table.rs locals, and survives use<...>", () => {
		const inDropAndHelper = [
			"impl TableStore {",
			"\tfn save_table(&self) { let _ = table::save(&self.base, &table); }",
			"\tfn end_dropped_batch(&self) { let _ = table::save(&self.base, &table); }",
			"\tfn sync_helper(&self) { let _ = self.save_table(&self.base, &table); }",
			"}",
			"impl<F: for<'a> Fn(&'a ())> Drop for Guard<F> {",
			"\tfn drop(&mut self) {",
			"\t\tlet _ = crate::table::save(&self.base, &table);",
			"\t\tlet _ = self.store.save_table(&self.base, &table);",
			'\t\tlet _ = gs_base::tasks::spawn_blocking("search", move || store.save_table(&b, &t));',
			"\t}",
			"}",
		].join("\n");
		assert.deepEqual(disallowedTableSaves(INDEX_FILE, inDropAndHelper), [
			`${INDEX_FILE}:3 table::save`,
			`${INDEX_FILE}:4 save_table`,
			`${INDEX_FILE}:8 table::save`,
			`${INDEX_FILE}:9 save_table`,
			`${INDEX_FILE}:10 save_table`,
		]);

		const moduleAliasesAndNestedUse = [
			"use crate::table as tbl;",
			"use crate::{embed::DIMS, table::{self as t2, save as persist}};",
			"fn a() { let _ = tbl::save(&b, &t); }",
			"fn b() { let _ = t2::save; }",
			"fn c() { let _ = persist(&b, &t); }",
		].join("\n");
		assert.deepEqual(disallowedTableSaves("crates/search/src/other.rs", moduleAliasesAndNestedUse), [
			"crates/search/src/other.rs:3 tbl::save",
			"crates/search/src/other.rs:4 t2::save",
			"crates/search/src/other.rs:5 persist(",
		]);

		const globAndPreciseCapture = [
			"use crate::{table::*};",
			"fn precise<'a>(&'a self) -> impl Iterator<Item = ()> + use<'a> {",
			"\tlet _ = table::save(&b, &t);",
			"\tlet _ = save(&b, &t);",
			"\tstd::iter::empty()",
			"}",
		].join("\n");
		assert.deepEqual(disallowedTableSaves("crates/search/src/other.rs", globAndPreciseCapture), [
			"crates/search/src/other.rs:3 table::save",
			"crates/search/src/other.rs:4 save(",
		]);

		const localInTableRs = [
			"pub(crate) fn save(base: &Path, table: &Table) -> io::Result<()> { Ok(()) }",
			"fn helper(base: &Path, table: &Table) {",
			"\tlet _ = save(base, table);",
			"\tlet _ = self::save(base, table);",
			"}",
		].join("\n");
		assert.deepEqual(disallowedTableSaves(TABLE_FILE, localInTableRs), [
			`${TABLE_FILE}:3 save(`,
			`${TABLE_FILE}:4 self::save(`,
		]);

		const allowed = [
			"impl TableStore {",
			"\tfn save_table(&self) { let _ = table::save(&self.base, &table); }",
			"\tasync fn flush(&self) {",
			'\t\tlet _ = gs_base::tasks::spawn_blocking("search", move || store.save_table(&b, &t)).await;',
			"\t}",
			"}",
			"impl Drop for CleanGuard {",
			"\tfn drop(&mut self) {",
			"\t\t// table::save(&self.base, &table);",
			'\t\tlet note = "self.store.save_table(&self.base, &table)";',
			"\t\tother.save();",
			"\t\tother::save();",
			"\t}",
			"}",
			"#[cfg(test)]",
			"mod tests {",
			"\tfn seed() { let _ = table::save(&base, &table); }",
			"}",
		].join("\n");
		assert.deepEqual(disallowedTableSaves(INDEX_FILE, allowed), []);
	});

	it("allows table::save only in TableStore::save_table and save_table only inside spawn_blocking outside Drop", () => {
		const searchFiles = appSources().filter(({ file }) => file.startsWith(SEARCH_SRC));
		const indexFile = searchFiles.find(({ file }) => file === INDEX_FILE);
		assert.ok(indexFile, `expected ${INDEX_FILE} to be scanned`);
		const indexTokens = rustTokens(indexFile.text, indexFile.code);
		assert.ok(allowedSaveTableSpan(indexFile.file, indexFile.code, indexTokens), `expected TableStore::save_table in ${INDEX_FILE}`);
		assert.ok(spawnBlockingSpans(indexTokens).length > 0, `expected spawn_blocking calls in ${INDEX_FILE}`);
		const found = searchFiles.flatMap(({ file, text, code }) => disallowedTableSaves(file, text, code));
		assert.deepEqual(
			found,
			[],
			`Call TableStore::save_table inside spawn_blocking (never inside Drop) instead of calling table::save or save_table directly in ${SEARCH_SRC}:\n${found.join("\n")}`,
		);
	});
});
