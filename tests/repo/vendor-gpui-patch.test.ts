/**
 * Keeps the patch surface of each vendored crate (`vendor/gpui-base`, `vendor/gpui-pre`, `vendor/gpui-pre-scheduler`)
 * honest and auditable: every file under its `src/` listed in its `NOTICE-MODIFICATIONS.md` must
 * exist and carry at least one `Modified for godspeed` marker (or be a godspeed-added file), and
 * every file with a `Modified for godspeed` marker must be documented in `NOTICE-MODIFICATIONS.md`.
 * `Cargo.lock` must build each vendored crate from its folder: when a GPUI Kit update moves a
 * crate's version, Cargo only warns that the patch was not used and builds the stock crate.
 */
import assert from "node:assert/strict";
import { readdirSync, readFileSync } from "node:fs";
import path from "node:path";
import { describe, it } from "node:test";

const ROOT = path.resolve(import.meta.dirname, "../..");
/** Each vendored crate and the fewest changed files its notice names, so a broken path match fails. */
const CRATES = { "gpui-base": 0, "gpui-pre": 10, "gpui-pre-scheduler": 2 };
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

/** What in `lockText` keeps each of `names` from being built from `vendor/<name>`. */
function lockProblems(lockText: string, names: string[]): string[] {
	const packages = lockText.split(/^(?=\[\[)/m).filter((section) => section.startsWith("[[package]]"));
	const problems: string[] = [];
	for (const name of names) {
		const entries = packages.filter((block) => block.includes(`\nname = "${name}"\n`));
		if (entries.length === 0) problems.push(`Cargo.lock has no ${name}, so vendor/${name} is not built`);
		for (const block of entries) {
			const source = /^source = "([^"]+)"/m.exec(block)?.[1];
			if (source) problems.push(`Cargo.lock takes ${name} from ${source}, not from vendor/${name}`);
		}
	}
	return problems;
}

/** Checks that documented files match marked files in a vendored crate's `src`. */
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

describe("vendored gpui patch audit", () => {
	for (const [name, fewest] of Object.entries(CRATES)) {
		it(`matches vendor/${name}/NOTICE-MODIFICATIONS.md against every Modified for godspeed file`, () => {
			const vendor = path.join(ROOT, "vendor", name);
			const noticeText = readFileSync(path.join(vendor, "NOTICE-MODIFICATIONS.md"), "utf-8");
			const files = new Map<string, string>();
			for (const rel of walkRs(path.join(vendor, "src"), vendor)) {
				files.set(rel, readFileSync(path.join(vendor, rel), "utf-8"));
			}
			assert.deepEqual(patchSurfaceProblems(noticeText, files), []);
			assert.ok(documentedPaths(noticeText).length >= fewest, `expected vendor/${name} documented patch files`);
		});
	}

	it("builds every vendored crate from its folder, and lists every one of them here", () => {
		const folders = readdirSync(path.join(ROOT, "vendor"), { withFileTypes: true })
			.filter((entry) => entry.isDirectory())
			.map((entry) => entry.name)
			.sort();
		assert.deepEqual(folders, Object.keys(CRATES).sort(), "the folders in vendor/ and CRATES differ");
		assert.deepEqual(lockProblems(readFileSync(path.join(ROOT, "Cargo.lock"), "utf-8"), folders), []);
	});

	it("catches a vendored crate that Cargo.lock takes from crates.io, or not at all", () => {
		const registry = "registry+https://github.com/rust-lang/crates.io-index";
		const lock = [
			"version = 4",
			"",
			"[[package]]",
			'name = "a"',
			'version = "1.0.0"',
			"",
			"[[package]]",
			'name = "b"',
			'version = "1.0.1"',
			`source = "${registry}"`,
			'checksum = "00"',
			"",
			"[[patch.unused]]",
			'name = "b"',
			'version = "1.0.0"',
			"",
		].join("\n");
		assert.deepEqual(lockProblems(lock, ["a", "b", "c"]), [
			`Cargo.lock takes b from ${registry}, not from vendor/b`,
			"Cargo.lock has no c, so vendor/c is not built",
		]);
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
