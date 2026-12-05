/**
 * Keeps the vendored `vendor/gpui-pre` patch surface honest and auditable:
 * every file under `vendor/gpui-pre/src/` listed in `NOTICE-MODIFICATIONS.md` must exist and carry
 * at least one `Modified for godspeed` marker (or be a godspeed-added file), and every file with a
 * `Modified for godspeed` marker must be documented in `NOTICE-MODIFICATIONS.md`.
 */
import assert from "node:assert/strict";
import { readdirSync, readFileSync } from "node:fs";
import path from "node:path";
import { describe, it } from "node:test";

const ROOT = path.resolve(import.meta.dirname, "../..");
const VENDOR = path.join(ROOT, "vendor", "gpui-pre");
const NOTICE = path.join(VENDOR, "NOTICE-MODIFICATIONS.md");
const MARKER = "Modified for godspeed";

/** Extracts Rust source paths under `src` mentioned in `NOTICE-MODIFICATIONS.md`. */
function documentedPaths(noticeText: string): string[] {
	const found = new Set<string>();
	for (const match of noticeText.matchAll(/`(src\/[a-zA-Z0-9_./-]+\.rs)`/g)) {
		found.add(match[1]!);
	}
	return [...found].sort();
}

/** Recursively lists `.rs` files under `dir`, relative to `base` using POSIX slashes. */
function walkRs(dir: string, base: string): string[] {
	const out: string[] = [];
	for (const entry of readdirSync(dir, { withFileTypes: true })) {
		const full = path.join(dir, entry.name);
		if (entry.isDirectory()) out.push(...walkRs(full, base));
		else if (entry.isFile() && entry.name.endsWith(".rs")) out.push(path.relative(base, full).replaceAll("\\", "/"));
	}
	return out.sort();
}

/** Checks that documented files match marked files in `vendor/gpui-pre/src`. */
function patchSurfaceProblems(noticeText: string, files: Map<string, string>): string[] {
	const documented = new Set(documentedPaths(noticeText));
	const marked = new Set<string>();
	for (const [rel, text] of files) {
		if (text.includes(MARKER)) marked.add(rel);
	}
	const problems: string[] = [];
	for (const rel of documented) {
		if (!files.has(rel)) problems.push(`NOTICE-MODIFICATIONS.md names missing file ${rel}`);
		else if (!marked.has(rel)) problems.push(`NOTICE-MODIFICATIONS.md names ${rel}, but it has no "${MARKER}" marker`);
	}
	for (const rel of marked) {
		if (!documented.has(rel)) problems.push(`${rel} has "${MARKER}", but is missing from NOTICE-MODIFICATIONS.md`);
	}
	return problems;
}

describe("vendor/gpui-pre patch audit", () => {
	it("matches NOTICE-MODIFICATIONS.md against every Modified for godspeed file", () => {
		const noticeText = readFileSync(NOTICE, "utf-8");
		const files = new Map<string, string>();
		for (const rel of walkRs(path.join(VENDOR, "src"), VENDOR)) {
			files.set(rel, readFileSync(path.join(VENDOR, rel), "utf-8"));
		}
		assert.deepEqual(patchSurfaceProblems(noticeText, files), []);
		assert.ok(documentedPaths(noticeText).length >= 10, "expected vendor/gpui-pre documented patch files");
	});

	it("catches undocumented markers, missing markers, and missing files", () => {
		const notice = "| `src/a.rs` | ok |\n| `src/missing.rs` | gone |\n| `src/unmarked.rs` | forgot |\n";
		const files = new Map<string, string>([
			["src/a.rs", `// ${MARKER}\nfn a() {}`],
			["src/unmarked.rs", "fn b() {}"],
			["src/undoc.rs", `// ${MARKER}\nfn c() {}`],
		]);
		assert.deepEqual(patchSurfaceProblems(notice, files), [
			"NOTICE-MODIFICATIONS.md names missing file src/missing.rs",
			`NOTICE-MODIFICATIONS.md names src/unmarked.rs, but it has no "${MARKER}" marker`,
			`src/undoc.rs has "${MARKER}", but is missing from NOTICE-MODIFICATIONS.md`,
		]);
	});
});
