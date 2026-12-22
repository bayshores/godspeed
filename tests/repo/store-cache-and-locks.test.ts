/**
 * Production code under `crates/store/src/` must keep four cache-and-lock invariants:
 * 1. No pre-write cache eviction: never call `<file_cache>.remove(...)` before a disk write or
 *    delete in the same execution path (use `FileCache::invalidate_after` or
 *    `FileCache::invalidate_many_after` so concurrent readers cannot re-cache stale bytes).
 * 2. No hand-rolled `Mutex<HashMap<...>>` / `RwLock<HashMap<...>>` (or `BTreeMap`) caches outside
 *    `crates/store/src/file_cache.rs` (including 1-hop wrapper structs holding a map).
 * 3. No unlocked `load_json` or `read_json_or_set_aside`: every call or function-item reference must execute
 *    while holding a bound `locks.lock(...)` guard (either directly in the same enclosing block
 *    or at every in-file caller of a private helper).
 * 4. No save from a read that hides its failure: a function that writes, itself or through an
 *    in-file helper, never reads with `read_json_or_set_aside`, itself or through a private
 *    in-file helper. There a file that could not be read looks like none, and the save replaces it.
 */
import assert from "node:assert/strict";
import { describe, it } from "node:test";
import { appSources, readAppCode, rustFunctions, rustTokens, type RustToken } from "./rust-source.ts";

const STORE_SRC = "crates/store/src/";
const FILE_CACHE_FILE = "crates/store/src/file_cache.rs";

/** The reads that may set a damaged file aside, so a save beside them must wait. */
const SET_ASIDE_READS = ["load_json", "read_json_or_set_aside"];

const DISK_WRITES = new Set([
	"write_json_atomic",
	"write_text_atomic",
	"write_text_over",
	"write_atomic",
	"write_atomic_pair",
	"write_atomic_batch",
	"write_stamped",
	"write_all",
	"OpenOptions",
	"remove_file",
	"remove_dir_all",
	"remove_if_present",
	"rename",
	"append_lines",
	"write_job",
	"write_chat",
	"write_space",
	"write_source_map",
]);

const isIdent = (token: RustToken | undefined) => /^[A-Za-z_]\w*$/.test(token?.text ?? "");

type StoreImports = {
	fsxModules: Set<string>;
	reads: Set<string>;
	locks: Set<string>;
	maps: Set<string>;
	useSpans: [number, number][];
};

/** Parses every `use` statement in `tokens` (skipping Rust 2024 `use<...>`) for `fsx`, `SET_ASIDE_READS`, lock, and map aliases. */
function scanStoreImports(tokens: RustToken[]): StoreImports {
	const fsxModules = new Set<string>(["fsx"]);
	const reads = new Set<string>(SET_ASIDE_READS);
	const locks = new Set<string>(["Mutex", "RwLock"]);
	const maps = new Set<string>(["HashMap", "BTreeMap"]);
	const useSpans: [number, number][] = [];

	const recordLeaf = (prefix: string[], leaf: string, alias?: string) => {
		const bound = alias ?? leaf;
		if (leaf === "fsx") fsxModules.add(bound);
		else if (leaf === "self" && prefix.at(-1) === "fsx") fsxModules.add(bound);
		else if (SET_ASIDE_READS.includes(leaf)) reads.add(bound);
		else if (leaf === "Mutex" || leaf === "RwLock") locks.add(bound);
		else if (leaf === "HashMap" || leaf === "BTreeMap") maps.add(bound);
	};

	const walkTree = (at: number, prefix: string[]): number => {
		if (tokens[at]?.text === "{") {
			for (at++; at < tokens.length && tokens[at]!.text !== "}" && tokens[at]!.text !== ";"; ) {
				at = walkTree(at, prefix);
				if (tokens[at]?.text === ",") at++;
			}
			return tokens[at]?.text === "}" ? at + 1 : at;
		}
		if (tokens[at]?.text === "*") return at + 1;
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
	return { fsxModules, reads, locks, maps, useSpans };
}

/** Matching `{` -> `}` index map for a token slice. */
function braceMap(tokens: RustToken[]): Map<number, number> {
	const closes = new Map<number, number>();
	const open: number[] = [];
	tokens.forEach((token, i) => {
		if (token.text === "{") open.push(i);
		else if (token.text === "}" && open.length > 0) closes.set(open.pop()!, i);
	});
	return closes;
}

/** Innermost enclosing `{` index around `idx` in a function body (0 is the body's opening brace). */
function enclosingBrace(closes: Map<number, number>, idx: number): number {
	let best = 0;
	for (const [open, close] of closes) {
		if (open < idx && idx < close && open > best) best = open;
	}
	return best;
}

/** Collects struct field and function parameter names typed as `FileCache<...>`. */
function fileCacheNames(tokens: RustToken[]): Set<string> {
	const names = new Set<string>();
	for (let i = 0; i + 2 < tokens.length; i++) {
		if (!isIdent(tokens[i]) || tokens[i + 1]?.text !== ":") continue;
		if (tokens[i + 2]?.text === ":") continue; // path `::`, not type annotation
		let j = i + 2;
		while (j < tokens.length && (tokens[j]!.text === "&" || tokens[j]!.text === "mut" || tokens[j]!.text.startsWith("'"))) j++;
		while (j + 2 < tokens.length && isIdent(tokens[j]) && tokens[j + 1]?.text === ":" && tokens[j + 2]?.text === ":") j += 3;
		if (tokens[j]?.text === "FileCache") names.add(tokens[i]!.text);
	}
	return names;
}

/** Whether token `k` in `body` is a disk write or delete operation. */
function diskWriteAt(body: RustToken[], k: number): string | undefined {
	const text = body[k]!.text;
	if (DISK_WRITES.has(text)) {
		if (text === "OpenOptions") return text;
		if (body[k + 1]?.text === "(" && body[k - 1]?.text !== "fn") return text;
	}
	if (text === "write" && body[k + 1]?.text === "(" && body[k - 1]?.text === ":" && body[k - 2]?.text === ":" && body[k - 3]?.text === "fs") {
		return "fs::write";
	}
	return undefined;
}

/**
 * Rule 1: catches `<file_cache>.remove(...)` followed by a disk write/delete in the same execution
 * path of any function under `crates/store/src/` (outside `file_cache.rs`). Early-exit blocks
 * that `return` before reaching any disk write are allowed.
 */
function preWriteCacheEvictions(file: string, text: string, tokens: RustToken[]): string[] {
	if (file === FILE_CACHE_FILE) return [];
	const caches = fileCacheNames(tokens);
	if (caches.size === 0) return [];
	const lineAt = (offset: number) => text.slice(0, offset).split("\n").length;
	const found: string[] = [];

	for (const fn of rustFunctions(tokens)) {
		const body = fn.body;
		const closes = braceMap(body);
		for (let i = 2; i + 1 < body.length; i++) {
			if (body[i]!.text !== "remove" || body[i + 1]!.text !== "(") continue;
			const isMethod = body[i - 1]!.text === "." && caches.has(body[i - 2]!.text);
			const isUfcs = i >= 3 && body[i - 1]!.text === ":" && body[i - 2]!.text === ":" && body[i - 3]!.text === "FileCache";
			if (!isMethod && !isUfcs) continue;
			const receiver = isMethod ? body[i - 2]!.text : "FileCache";

			const blockOpen = enclosingBrace(closes, i);
			const blockClose = closes.get(blockOpen) ?? body.length - 1;
			// If the enclosing block unconditionally returns after `.remove(...)` without writing first,
			// it exits the function on a missing/invalid path rather than before a later disk write.
			let returnsEarly = false;
			let depth = 0;
			let writeInBlock: string | undefined;
			for (let j = i + 1; j < blockClose; j++) {
				const mark = body[j]!.text;
				if (mark === "{") {
					depth++;
					continue;
				}
				if (mark === "}") {
					depth--;
					continue;
				}
				writeInBlock ??= diskWriteAt(body, j);
				if (depth === 0 && mark === "return") {
					let retDepth = 0;
					for (let k = j + 1; k < blockClose; k++) {
						const retMark = body[k]!.text;
						if (retMark === "{") retDepth++;
						else if (retMark === "}") retDepth--;
						else if (retDepth === 0 && retMark === ";") break;
						writeInBlock ??= diskWriteAt(body, k);
					}
					if (!writeInBlock) returnsEarly = true;
					break;
				}
			}
			if (returnsEarly) continue;

			let laterWrite = writeInBlock;
			if (!laterWrite) {
				for (let j = i + 1; j < body.length; j++) {
					const write = diskWriteAt(body, j);
					if (write) {
						laterWrite = write;
						break;
					}
				}
			}
			if (laterWrite) {
				found.push(`${file}:${lineAt(body[i]!.at)} ${receiver}.remove(...) before ${laterWrite}`);
			}
		}
	}
	return found;
}

/** Collects local struct names (record or tuple structs) whose definition contains a map (`HashMap` / `BTreeMap` or alias) field. */
function mapStructNames(tokens: RustToken[], maps: Set<string>): Set<string> {
	const closes = braceMap(tokens);
	const names = new Set<string>();
	for (let i = 0; i + 2 < tokens.length; i++) {
		if (tokens[i]!.text !== "struct" || !isIdent(tokens[i + 1])) continue;
		const name = tokens[i + 1]!.text;
		let at = i + 2;
		if (tokens[at]?.text === "<") {
			let g = 0;
			while (at < tokens.length) {
				if (tokens[at]!.text === "<") g++;
				else if (tokens[at]!.text === ">" && --g === 0) {
					at++;
					break;
				}
				at++;
			}
		}
		while (at < tokens.length && !["{", "(", ";"].includes(tokens[at]!.text)) at++;
		const open = tokens[at]?.text;
		let close: number;
		if (open === "{") {
			close = closes.get(at) ?? tokens.length - 1;
		} else if (open === "(") {
			let p = 0;
			close = at;
			for (; close < tokens.length; close++) {
				if (tokens[close]!.text === "(") p++;
				else if (tokens[close]!.text === ")" && --p === 0) break;
			}
		} else {
			continue;
		}
		for (let j = at + 1; j < close; j++) {
			if (maps.has(tokens[j]!.text)) {
				names.add(name);
				break;
			}
		}
	}
	return names;
}

/**
 * Rule 2: catches hand-rolled `Mutex<HashMap<...>>`, `RwLock<HashMap<...>>`, `BTreeMap` equivalents
 * (including `use ... as` aliases), and 1-hop `Mutex<MyMapStruct>` wrappers outside `file_cache.rs`.
 */
function handRolledMapCaches(file: string, text: string, tokens: RustToken[], imports: StoreImports): string[] {
	if (file === FILE_CACHE_FILE) return [];
	const mapStructs = mapStructNames(tokens, imports.maps);
	const lineAt = (offset: number) => text.slice(0, offset).split("\n").length;
	const found: string[] = [];

	for (let i = 0; i + 2 < tokens.length; i++) {
		const lockType = tokens[i]!.text;
		if (!imports.locks.has(lockType) || tokens[i + 1]!.text !== "<") continue;
		let depth = 0;
		for (let j = i + 1; j < tokens.length; j++) {
			const mark = tokens[j]!.text;
			if (mark === "<") depth++;
			else if (mark === ">") {
				if (--depth === 0) break;
			} else if (imports.maps.has(mark) || mapStructs.has(mark)) {
				found.push(`${file}:${lineAt(tokens[i]!.at)} ${lockType}<${mark}>`);
				break;
			}
		}
	}
	return found;
}

/**
 * Collects names of functions in the file that return a lock guard directly from `locks.lock(...)`
 * (e.g. `fn lock_job(&self, id: &str) -> Guard { self.locks.lock(...) }`).
 */
function lockHelperNames(fns: { name: string; body: RustToken[] }[]): Set<string> {
	const helpers = new Set<string>();
	for (const fn of fns) {
		const body = fn.body;
		for (let i = 2; i + 1 < body.length; i++) {
			if (body[i]!.text !== "lock" || body[i + 1]!.text !== "(" || body[i - 1]!.text !== "." || body[i - 2]!.text !== "locks") continue;
			let exprStart = i - 2;
			while (exprStart >= 2 && body[exprStart - 1]!.text === "." && isIdent(body[exprStart - 2])) exprStart -= 2;
			let depth = 0;
			let end = i + 1;
			for (; end < body.length; end++) {
				if (body[end]!.text === "(") depth++;
				else if (body[end]!.text === ")" && --depth === 0) break;
			}
			const before = body[exprStart - 1]?.text;
			const after = body[end + 1]?.text;
			const isExplicitReturn = before === "return" && (after === ";" || after === "}");
			const isTailReturn = ["{", ";", "}"].includes(before ?? "") && after === "}";
			if (isExplicitReturn || isTailReturn) {
				helpers.add(fn.name);
				break;
			}
		}
	}
	return helpers;
}

/** True when `body` holds a bound `locks.lock(...)` (or in-file lock-helper) guard whose enclosing scope still covers `targetIdx` without an explicit `drop(guard)` before it. */
function hasLiveLockAt(body: RustToken[], closes: Map<number, number>, targetIdx: number, lockHelpers: Set<string>): boolean {
	for (let i = 0; i + 1 < targetIdx; i++) {
		const isDirect = i >= 2 && body[i]!.text === "lock" && body[i + 1]!.text === "(" && body[i - 1]!.text === "." && body[i - 2]!.text === "locks";
		const isHelper = lockHelpers.has(body[i]!.text) && body[i + 1]!.text === "(" && body[i - 1]?.text !== "fn";
		if (!isDirect && !isHelper) continue;
		// Verify the lock result is bound to a named local (not dropped immediately via `let _ =` or bare statement).
		let stmt = isDirect ? i - 2 : i;
		while (stmt > 0 && ![";", "{", "}"].includes(body[stmt - 1]!.text)) stmt--;
		const boundName = body[stmt]?.text === "let" ? (body[stmt + 1]?.text === "mut" ? body[stmt + 2]?.text : body[stmt + 1]?.text) : undefined;
		if (!boundName || boundName === "_") continue;
		const lockBlockOpen = enclosingBrace(closes, i);
		const lockBlockClose = closes.get(lockBlockOpen) ?? body.length - 1;
		if (!(lockBlockOpen < targetIdx && targetIdx < lockBlockClose)) continue;
		let droppedBefore = false;
		for (let k = i + 1; k + 3 < targetIdx; k++) {
			if (body[k]!.text === "drop" && body[k + 1]!.text === "(" && body[k + 2]!.text === boundName && body[k + 3]!.text === ")") {
				droppedBefore = true;
				break;
			}
		}
		if (!droppedBefore) return true;
	}
	return false;
}

/** Whether `fn` at its `fn` keyword index in `tokens` has a `pub` modifier immediately before it. */
function isPubFn(tokens: RustToken[], bodyStartOffset: number): boolean {
	const braceIdx = tokens.findIndex((t) => t.at === bodyStartOffset);
	if (braceIdx < 0) return false;
	let fnIdx = braceIdx - 1;
	let depth = 0;
	while (fnIdx >= 0) {
		const mark = tokens[fnIdx]!.text;
		if (mark === ")" || mark === "]") depth++;
		else if (mark === "(" || mark === "[") depth--;
		else if (depth === 0 && mark === "fn") break;
		fnIdx--;
	}
	if (fnIdx <= 0) return false;
	for (let k = fnIdx - 1; k >= 0; k--) {
		const word = tokens[k]!.text;
		if (word === "pub") return true;
		if (["async", "unsafe", "const", "extern"].includes(word)) continue;
		if (word === ")") {
			while (k > 0 && tokens[k]!.text !== "(") k--;
			continue;
		}
		if (word.startsWith('"')) continue;
		break;
	}
	return false;
}

/**
 * Rule 3: every `SET_ASIDE_READS` call or function-item reference in `crates/store/src/`
 * must execute while holding a bound `locks.lock(...)` guard, either directly in the enclosing
 * function or at every in-file caller of a private helper.
 */
function unlockedSetAsideReads(file: string, text: string, tokens: RustToken[], imports: StoreImports): string[] {
	const { fsxModules: modules, reads, useSpans } = imports;
	const inUse = (at: number) => useSpans.some(([from, to]) => at >= from && at < to);
	const lineAt = (offset: number) => text.slice(0, offset).split("\n").length;

	const fns = rustFunctions(tokens).map((fn) => ({
		...fn,
		closes: braceMap(fn.body),
		isPub: isPubFn(tokens, fn.body[0]!.at),
	}));

	const fnNames = new Set(fns.map((fn) => fn.name));
	const callersOf = new Map<string, { caller: (typeof fns)[number]; callIdx: number }[]>();
	for (const fn of fns) {
		for (let i = 0; i + 1 < fn.body.length; i++) {
			const name = fn.body[i]!.text;
			if (!fnNames.has(name) || fn.body[i + 1]!.text !== "(" || fn.body[i - 1]?.text === "fn") continue;
			const list = callersOf.get(name) ?? [];
			list.push({ caller: fn, callIdx: i });
			callersOf.set(name, list);
		}
	}

	const lockHelpers = lockHelperNames(fns);

	// Memoized check: true iff `fn` is private, called at least once in this file, and every call
	// site executes under a live `locks.lock(...)` guard (directly or transitively).
	const memo = new Map<string, boolean>();
	const everyCallerLocked = (fn: (typeof fns)[number], visiting: Set<string>): boolean => {
		if (fn.isPub) return false;
		const cached = memo.get(fn.name);
		if (cached !== undefined) return cached;
		if (visiting.has(fn.name)) return false;
		const sites = callersOf.get(fn.name) ?? [];
		if (sites.length === 0) return false;
		visiting.add(fn.name);
		const safe = sites.every(({ caller, callIdx }) => hasLiveLockAt(caller.body, caller.closes, callIdx, lockHelpers) || everyCallerLocked(caller, visiting));
		visiting.delete(fn.name);
		memo.set(fn.name, safe);
		return safe;
	};

	const found: string[] = [];
	for (const fn of fns) {
		const body = fn.body;
		for (let i = 0; i < body.length; i++) {
			const token = body[i]!;
			if (inUse(token.at)) continue;

			let matchIdx: number | undefined;
			let label: string | undefined;
			if (
				modules.has(token.text) &&
				body[i + 1]?.text === ":" &&
				body[i + 2]?.text === ":" &&
				SET_ASIDE_READS.includes(body[i + 3]?.text ?? "")
			) {
				matchIdx = i;
				label = `${token.text}::${body[i + 3]!.text}`;
				i += 3;
			} else if (reads.has(token.text) && body[i - 1]?.text !== "." && body[i - 1]?.text !== ":" && body[i - 1]?.text !== "fn") {
				matchIdx = i;
				label = token.text;
			}
			if (matchIdx === undefined || label === undefined) continue;

			if (!hasLiveLockAt(body, fn.closes, matchIdx, lockHelpers) && !everyCallerLocked(fn, new Set())) {
				found.push(`${file}:${lineAt(token.at)} unlocked ${label} in ${fn.name}`);
			}
		}
	}
	return found;
}

/**
 * Rule 4: catches a function that both writes to disk and reads with `read_json_or_set_aside`,
 * directly or through in-file helpers. A public read is not followed, because its own callers
 * already take none as nothing to change.
 */
function savesFromHiddenFailures(file: string, text: string, tokens: RustToken[]): string[] {
	const fns = rustFunctions(tokens).map((fn) => ({ ...fn, isPub: isPubFn(tokens, fn.body[0]!.at) }));
	/** The functions that do `direct`, or call one that does and that `followed` lets through. */
	const reaching = (direct: (body: RustToken[], k: number) => boolean, followed: (fn: (typeof fns)[number]) => boolean) => {
		const found = new Set(fns.filter((fn) => fn.body.some((_, k) => direct(fn.body, k))));
		for (let before = -1; before !== found.size; ) {
			before = found.size;
			const helpers = new Set([...found].filter(followed).map((fn) => fn.name));
			for (const fn of fns) {
				if (fn.body.some((token, k) => helpers.has(token.text) && fn.body[k + 1]?.text === "(" && fn.body[k - 1]?.text !== "fn")) found.add(fn);
			}
		}
		return found;
	};
	const writers = reaching((body, k) => diskWriteAt(body, k) !== undefined, () => true);
	const readers = reaching((body, k) => body[k]!.text === "read_json_or_set_aside", (fn) => !fn.isPub);
	return fns
		.filter((fn) => writers.has(fn) && readers.has(fn))
		.map((fn) => `${file}:${text.slice(0, fn.body[0]!.at).split("\n").length} ${fn.name} saves after read_json_or_set_aside`);
}

function storeCacheAndLockViolations(file: string, text: string, code = readAppCode(text).code): string[] {
	const tokens = rustTokens(text, code);
	const imports = scanStoreImports(tokens);
	return [
		...preWriteCacheEvictions(file, text, tokens),
		...handRolledMapCaches(file, text, tokens, imports),
		...unlockedSetAsideReads(file, text, tokens, imports),
		...savesFromHiddenFailures(file, text, tokens),
	];
}

describe("store cache safety and locked set-aside reads", () => {
	it("catches pre-write cache eviction, hand-rolled Mutex<HashMap> caches, and unlocked read_json_or_set_aside", () => {
		const preWrite = [
			"struct DemoStore { cache: FileCache<String, String> }",
			"impl DemoStore {",
			"\tfn bad_write(&self, id: &str) {",
			"\t\tself.cache.remove(id);",
			"\t\tlet _ = fsx::write_json_atomic(&file, &v);",
			"\t}",
			"\tfn bad_ufcs(&self, id: &str) {",
			"\t\tFileCache::remove(&self.cache, id);",
			"\t\tlet _ = fsx::write_json_atomic(&file, &v);",
			"\t}",
			"\tfn bad_return_write(&self, id: &str) -> Result<(), String> {",
			"\t\tself.cache.remove(id);",
			"\t\treturn fsx::write_json_atomic(&file, &v);",
			"\t}",
			"\tfn bad_nested_before_return(&self, id: &str) -> Result<(), String> {",
			"\t\tself.cache.remove(id);",
			"\t\tif cond { fsx::write_json_atomic(&file, &v)?; }",
			"\t\treturn Ok(());",
			"\t}",
			"\tfn good_write(&self, id: &str) {",
			"\t\tlet _ = self.cache.invalidate_after(id, || fsx::write_json_atomic(&file, &v));",
			"\t}",
			"\tfn post_write(&self, id: &str) {",
			"\t\tlet _ = fsx::write_json_atomic(&file, &v);",
			"\t\tself.cache.remove(id);",
			"\t}",
			"\tfn early_return_then_write(&self, id: &str) -> Option<()> {",
			"\t\tlet Some(file) = check(id) else { self.cache.remove(id); return None; };",
			"\t\tlet _ = fsx::write_json_atomic(&file, &v);",
			"\t\tSome(())",
			"\t}",
			"}",
		].join("\n");
		assert.deepEqual(storeCacheAndLockViolations("crates/store/src/demo.rs", preWrite), [
			"crates/store/src/demo.rs:4 cache.remove(...) before write_json_atomic",
			"crates/store/src/demo.rs:8 FileCache.remove(...) before write_json_atomic",
			"crates/store/src/demo.rs:12 cache.remove(...) before write_json_atomic",
			"crates/store/src/demo.rs:16 cache.remove(...) before write_json_atomic",
		]);

		const handRolled = [
			"use parking_lot::Mutex as Mu;",
			"use std::collections::HashMap as Map;",
			"struct Inner { map: HashMap<String, String> }",
			"struct TupleWrap(HashMap<String, String>);",
			"struct BadStore {",
			"\ta: Mutex<HashMap<String, String>>,",
			"\tb: RwLock<BTreeMap<String, String>>,",
			"\tc: Mutex<Inner>,",
			"\td: Mu<Map<String, String>>,",
			"\te: Mutex<TupleWrap>,",
			"\tok: Mutex<()>,",
			"}",
		].join("\n");
		assert.deepEqual(storeCacheAndLockViolations("crates/store/src/demo.rs", handRolled), [
			"crates/store/src/demo.rs:6 Mutex<HashMap>",
			"crates/store/src/demo.rs:7 RwLock<BTreeMap>",
			"crates/store/src/demo.rs:8 Mutex<Inner>",
			"crates/store/src/demo.rs:9 Mu<Map>",
			"crates/store/src/demo.rs:10 Mutex<TupleWrap>",
		]);
		assert.deepEqual(storeCacheAndLockViolations(FILE_CACHE_FILE, handRolled), []);

		const locks = [
			"use gs_base::fsx::{self as f, read_json_or_set_aside as read_aside};",
			"impl Store {",
			"\tpub fn unlocked_direct(&self) { let _ = fsx::read_json_or_set_aside(&p); }",
			"\tpub fn unlocked_alias(&self) { let _ = f::read_json_or_set_aside(&p); let _ = read_aside(&p); }",
			"\tpub fn dropped_lock(&self) { { let _g = self.locks.lock(k); } let _ = fsx::read_json_or_set_aside(&p); }",
			"\tpub fn explicitly_dropped_lock(&self) { let g = self.locks.lock(k); drop(g); let _ = fsx::read_json_or_set_aside(&p); }",
			"\tpub fn unbound_lock(&self) { let _ = self.locks.lock(k); let _ = fsx::read_json_or_set_aside(&p); }",
			"\tpub fn lock_after(&self) { let _ = fsx::read_json_or_set_aside(&p); let _g = self.locks.lock(k); }",
			"\tpub fn locked_ok(&self) { let _g = self.locks.lock(k); let _ = fsx::read_json_or_set_aside(&p); drop(_g); }",
			"\tpub fn locked_via_lock_helper(&self) { let _g = self.lock_item(); let _ = fsx::read_json_or_set_aside(&p); }",
			"\tpub fn fake_lock_helper_still_caught(&self) { let _g = self.not_a_lock(); let _ = fsx::read_json_or_set_aside(&p); }",
			"\tpub fn discarded_lock_helper_still_caught(&self) { let _g = self.drops_lock(); let _ = fsx::read_json_or_set_aside(&p); }",
			"\tpub fn wrapped_drop_helper_still_caught(&self) { let _g = self.drops_in_call(); let _ = fsx::read_json_or_set_aside(&p); }",
			"\tfn lock_item(&self) -> Guard { self.locks.lock(k) }",
			"\tfn not_a_lock(&self) { let _g = self.locks.lock(k); }",
			"\tfn drops_lock(&self) { self.locks.lock(k); }",
			"\tfn drops_in_call(&self) { drop(self.locks.lock(k)); }",
			"\tpub fn locked_via_helper(&self) { let _g = self.locks.lock(k); self.good_helper(); }",
			"\tfn good_helper(&self) { let _ = fsx::read_json_or_set_aside(&p); }",
			"\tpub fn unlocked_caller(&self) { self.mixed_helper(); }",
			"\tpub fn locked_caller(&self) { let _g = self.locks.lock(k); self.mixed_helper(); }",
			"\tfn mixed_helper(&self) { let _ = fsx::read_json_or_set_aside(&p); }",
			"\tpub fn unlocked_load(&self) { let _ = fsx::load_json(&p); }",
			"}",
			"#[cfg(test)]",
			"mod tests {",
			"\tfn seed() { let _ = fsx::read_json_or_set_aside(&p); }",
			"}",
		].join("\n");
		assert.deepEqual(storeCacheAndLockViolations("crates/store/src/demo.rs", locks), [
			"crates/store/src/demo.rs:3 unlocked fsx::read_json_or_set_aside in unlocked_direct",
			"crates/store/src/demo.rs:4 unlocked f::read_json_or_set_aside in unlocked_alias",
			"crates/store/src/demo.rs:4 unlocked read_aside in unlocked_alias",
			"crates/store/src/demo.rs:5 unlocked fsx::read_json_or_set_aside in dropped_lock",
			"crates/store/src/demo.rs:6 unlocked fsx::read_json_or_set_aside in explicitly_dropped_lock",
			"crates/store/src/demo.rs:7 unlocked fsx::read_json_or_set_aside in unbound_lock",
			"crates/store/src/demo.rs:8 unlocked fsx::read_json_or_set_aside in lock_after",
			"crates/store/src/demo.rs:11 unlocked fsx::read_json_or_set_aside in fake_lock_helper_still_caught",
			"crates/store/src/demo.rs:12 unlocked fsx::read_json_or_set_aside in discarded_lock_helper_still_caught",
			"crates/store/src/demo.rs:13 unlocked fsx::read_json_or_set_aside in wrapped_drop_helper_still_caught",
			"crates/store/src/demo.rs:22 unlocked fsx::read_json_or_set_aside in mixed_helper",
			"crates/store/src/demo.rs:23 unlocked fsx::load_json in unlocked_load",
		]);
	});

	it("catches a save made from a read that hides its failure", () => {
		const saves = [
			"impl Store {",
			"\tpub fn direct(&self) { let _g = self.locks.lock(k); let old = fsx::read_json_or_set_aside(&p); fsx::write_json_atomic(&p, &old); }",
			"\tpub fn through_helpers(&self) { let _g = self.locks.lock(k); let old = self.held(); self.put(&old); }",
			"\tpub fn sees_the_failure(&self) { let _g = self.locks.lock(k); let old = fsx::load_json(&p)?; self.put(&old); }",
			"\tpub fn only_reads(&self) { let _g = self.locks.lock(k); self.held(); }",
			"\tpub fn saves_what_a_public_read_found(&self) { let _g = self.locks.lock(k); let old = self.only_reads(); self.put(&old); }",
			"\tfn held(&self) { fsx::read_json_or_set_aside(&p) }",
			"\tfn put(&self, v: &Json) { fsx::write_json_atomic(&p, v) }",
			"}",
		].join("\n");
		assert.deepEqual(storeCacheAndLockViolations("crates/store/src/demo.rs", saves), [
			"crates/store/src/demo.rs:2 direct saves after read_json_or_set_aside",
			"crates/store/src/demo.rs:3 through_helpers saves after read_json_or_set_aside",
		]);
	});

	it("enforces all four store cache and lock invariants across crates/store/src/", () => {
		const storeFiles = appSources().filter(({ file }) => file.startsWith(STORE_SRC));
		assert.ok(storeFiles.length > 0, `expected files under ${STORE_SRC}`);
		const found = storeFiles.flatMap(({ file, text, code }) => storeCacheAndLockViolations(file, text, code));
		assert.deepEqual(
			found,
			[],
			`Store cache or lock invariant violated in ${STORE_SRC}:\n${found.join("\n")}`,
		);
	});
});
