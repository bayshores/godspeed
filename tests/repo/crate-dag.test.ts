/**
 * Every workspace crate obeys the layer and import law in
 * docs/architecture/02-layers-and-the-import-law.md and docs/rust-server.md.
 * Cargo refuses dependency cycles, but cannot stop inverted edges across domains
 * (such as gs-runtime depending on gs-transcribe or gs-web, or gs-app bypassing gs-services).
 * Checks [dependencies], [build-dependencies], [target.*.dependencies],
 * [target.*.build-dependencies], dotted dependency keys, and renamed workspace dependencies;
 * dev-dependencies stay free for test fixtures and stand-ins.
 */
import assert from "node:assert/strict";
import { existsSync, readdirSync, readFileSync } from "node:fs";
import path from "node:path";
import { describe, it } from "node:test";

const root = path.resolve(import.meta.dirname, "../..");

/** Top-to-bottom crate order from docs/rust-server.md: a crate may only depend on crates earlier here. */
const LAYER_ORDER = [
	"gs-json",
	"gs-base",
	"gs-core",
	"gs-shell-rpc",
	"gs-runtime",
	"gs-engine",
	"gs-store",
	"gs-media",
	"gs-pdf",
	"gs-files",
	"gs-search",
	"gs-web",
	"gs-transcribe",
	"gs-agent",
	"gs-services",
	"gs-app",
] as const;

/** Allowed workspace crate dependencies per crate under the architecture layer law. */
const ALLOWED_DEPS: Record<string, readonly string[]> = {
	"gs-json": [],
	"gs-base": ["gs-json"],
	"gs-core": ["gs-json", "gs-base"],
	"gs-shell-rpc": ["gs-json", "gs-base"],
	"gs-runtime": ["gs-json", "gs-base", "gs-core"],
	"gs-engine": ["gs-json", "gs-base", "gs-core", "gs-runtime"],
	"gs-store": ["gs-json", "gs-base", "gs-core"],
	"gs-media": ["gs-json", "gs-base", "gs-core"],
	"gs-pdf": ["gs-json", "gs-base", "gs-media"],
	"gs-files": ["gs-json", "gs-base", "gs-core", "gs-pdf"],
	"gs-search": ["gs-json", "gs-base", "gs-core"],
	"gs-web": ["gs-json", "gs-base"],
	"gs-transcribe": ["gs-json", "gs-base", "gs-core", "gs-web"],
	"gs-agent": ["gs-json", "gs-base", "gs-core", "gs-shell-rpc", "gs-runtime", "gs-engine", "gs-store", "gs-media", "gs-pdf", "gs-search", "gs-web"],
	"gs-services": [
		"gs-json",
		"gs-base",
		"gs-core",
		"gs-shell-rpc",
		"gs-runtime",
		"gs-engine",
		"gs-store",
		"gs-media",
		"gs-pdf",
		"gs-files",
		"gs-search",
		"gs-web",
		"gs-transcribe",
		"gs-agent",
	],
	"gs-app": ["gs-json", "gs-base", "gs-core", "gs-shell-rpc", "gs-pdf", "gs-services"],
};

type CrateManifest = {
	file: string;
	name: string;
	deps: string[];
};

type WorkspaceConfig = {
	members: string[];
	/** Workspace dependency aliases whose real package name differs (`alias -> package`). */
	aliases: Map<string, string>;
};

/** Strips a `# ...` TOML comment outside single- and double-quoted strings. */
function stripTomlComment(line: string): string {
	let quote: "'" | '"' | null = null;
	for (let i = 0; i < line.length; i++) {
		const ch = line[i]!;
		if (quote === '"') {
			if (ch === "\\") i++;
			else if (ch === '"') quote = null;
		} else if (quote === "'") {
			if (ch === "'") quote = null;
		} else if (ch === '"' || ch === "'") {
			quote = ch;
		} else if (ch === "#") {
			return line.slice(0, i);
		}
	}
	return line;
}

/** Splits a TOML dotted key or section path on `.` outside single- and double-quoted segments. */
function splitDottedKey(raw: string): string[] {
	const parts: string[] = [];
	let cur = "";
	let quote: "'" | '"' | null = null;
	for (let i = 0; i < raw.length; i++) {
		const ch = raw[i]!;
		if (quote === '"') {
			if (ch === "\\" && i + 1 < raw.length) {
				cur += ch + raw[++i]!;
			} else {
				if (ch === '"') quote = null;
				cur += ch;
			}
		} else if (quote === "'") {
			if (ch === "'") quote = null;
			cur += ch;
		} else if (ch === '"' || ch === "'") {
			quote = ch;
			cur += ch;
		} else if (ch === ".") {
			parts.push(unquoteToml(cur));
			cur = "";
		} else {
			cur += ch;
		}
	}
	if (cur.trim() !== "") parts.push(unquoteToml(cur));
	return parts;
}

/** Unquotes a single- or double-quoted TOML string or key. */
function unquoteToml(raw: string): string {
	const trimmed = raw.trim();
	if ((trimmed.startsWith('"') && trimmed.endsWith('"')) || (trimmed.startsWith("'") && trimmed.endsWith("'"))) {
		return trimmed.slice(1, -1);
	}
	return trimmed;
}

/** Extracts a single- or double-quoted TOML string literal value, or undefined. */
function parseStringValue(raw: string): string | undefined {
	const match = /^(?:"([^"]+)"|'([^']+)')$/.exec(raw.trim());
	return match?.[1] ?? match?.[2];
}

/** Splits a TOML `key = value` line on the first `=` outside quotes. */
function splitAssignment(line: string): [lhs: string, rhs: string] | undefined {
	let quote: "'" | '"' | null = null;
	for (let i = 0; i < line.length; i++) {
		const ch = line[i]!;
		if (quote === '"') {
			if (ch === "\\") i++;
			else if (ch === '"') quote = null;
		} else if (quote === "'") {
			if (ch === "'") quote = null;
		} else if (ch === '"' || ch === "'") {
			quote = ch;
		} else if (ch === "=") {
			return [line.slice(0, i).trim(), line.slice(i + 1).trim()];
		}
	}
	return undefined;
}

/** Reads `package = "..."` or `package = '...'` inside an inline TOML table `{ ... }`. */
function inlinePackageRename(rhs: string): string | undefined {
	const match = /\bpackage\s*=\s*(?:"([^"]+)"|'([^']+)')/.exec(rhs);
	return match?.[1] ?? match?.[2];
}

/** Parses `[workspace].members` and renamed `[workspace.dependencies]` from root `Cargo.toml`. */
function parseWorkspaceRoot(toml: string): WorkspaceConfig {
	const members: string[] = [];
	const aliases = new Map<string, string>();
	let section: string[] = [];
	let inArrayTable = false;
	let collectingMembers = false;

	const takeMemberStrings = (chunk: string) => {
		for (const match of chunk.matchAll(/"([^"]+)"|'([^']+)'/g)) {
			members.push((match[1] ?? match[2])!);
		}
	};

	for (const raw of toml.split("\n")) {
		const line = stripTomlComment(raw).trim();
		if (line === "") continue;
		if (collectingMembers) {
			const end = line.indexOf("]");
			if (end !== -1) {
				takeMemberStrings(line.slice(0, end));
				collectingMembers = false;
			} else {
				takeMemberStrings(line);
			}
			continue;
		}
		if (line.startsWith("[[") && line.endsWith("]]")) {
			inArrayTable = true;
			section = splitDottedKey(line.slice(2, -2));
			continue;
		}
		if (line.startsWith("[") && line.endsWith("]")) {
			inArrayTable = false;
			section = splitDottedKey(line.slice(1, -1));
			continue;
		}
		if (inArrayTable) continue;
		const assigned = splitAssignment(line);
		if (!assigned) continue;
		const [lhs, rhs] = assigned;
		const full = [...section, ...splitDottedKey(lhs)];
		if (full.length === 2 && full[0] === "workspace" && full[1] === "members") {
			const open = rhs.indexOf("[");
			if (open !== -1) {
				const close = rhs.indexOf("]", open + 1);
				if (close !== -1) {
					takeMemberStrings(rhs.slice(open + 1, close));
				} else {
					takeMemberStrings(rhs.slice(open + 1));
					collectingMembers = true;
				}
			}
			continue;
		}
		if (full[0] === "workspace" && full[1] === "dependencies" && full.length >= 3) {
			const alias = full[2]!;
			const rest = full.slice(3);
			if (rest.length === 0) {
				const renamed = inlinePackageRename(rhs);
				if (renamed) aliases.set(alias, renamed);
			} else if (rest.length === 1 && rest[0] === "package") {
				const renamed = parseStringValue(rhs);
				if (renamed) aliases.set(alias, renamed);
			}
		}
	}
	return { members, aliases };
}

const DEP_TABLES = new Set(["dependencies", "build-dependencies"]);

/** Extracts `(entryKey, depKey, rest)` when `full` addresses a `[dependencies]` or `[build-dependencies]` entry (top-level or target-scoped). */
function depPathOf(full: string[]): { entryKey: string; depKey: string; rest: string[] } | undefined {
	if (full.length >= 2 && DEP_TABLES.has(full[0]!)) {
		return { entryKey: full.slice(0, 2).join("\0"), depKey: full[1]!, rest: full.slice(2) };
	}
	if (full.length >= 4 && full[0] === "target" && DEP_TABLES.has(full[2]!)) {
		return { entryKey: full.slice(0, 4).join("\0"), depKey: full[3]!, rest: full.slice(4) };
	}
	return undefined;
}

/** Parses `[package].name` and all runtime/build dependency package names from a crate `Cargo.toml`. */
function parseCargoManifest(toml: string, workspaceAliases: Map<string, string> = new Map()): { name: string; deps: string[] } {
	let name = "";
	const entries = new Map<string, { depKey: string; renamed?: string; workspace: boolean }>();
	let section: string[] = [];
	let inArrayTable = false;

	const entryFor = (entryKey: string, depKey: string) => {
		let info = entries.get(entryKey);
		if (!info) {
			info = { depKey, workspace: false };
			entries.set(entryKey, info);
		}
		return info;
	};

	for (const raw of toml.split("\n")) {
		const line = stripTomlComment(raw).trim();
		if (line === "") continue;
		if (line.startsWith("[[") && line.endsWith("]]")) {
			inArrayTable = true;
			section = splitDottedKey(line.slice(2, -2));
			continue;
		}
		if (line.startsWith("[") && line.endsWith("]")) {
			inArrayTable = false;
			section = splitDottedKey(line.slice(1, -1));
			const headerDep = depPathOf(section);
			if (headerDep && headerDep.rest.length === 0) entryFor(headerDep.entryKey, headerDep.depKey);
			continue;
		}
		if (inArrayTable) continue;
		const assigned = splitAssignment(line);
		if (!assigned) continue;
		const [lhs, rhs] = assigned;
		const full = [...section, ...splitDottedKey(lhs)];
		if (full.length === 2 && full[0] === "package" && full[1] === "name") {
			const parsed = parseStringValue(rhs);
			if (parsed) name = parsed;
			continue;
		}
		const dep = depPathOf(full);
		if (!dep) continue;
		const info = entryFor(dep.entryKey, dep.depKey);
		if (dep.rest.length === 0) {
			const renamed = inlinePackageRename(rhs);
			if (renamed) info.renamed = renamed;
			if (/\bworkspace\s*=\s*true\b/.test(rhs)) info.workspace = true;
		} else if (dep.rest.length === 1 && dep.rest[0] === "package") {
			const renamed = parseStringValue(rhs);
			if (renamed) info.renamed = renamed;
		} else if (dep.rest.length === 1 && dep.rest[0] === "workspace" && rhs === "true") {
			info.workspace = true;
		}
	}

	const deps = new Set<string>();
	for (const info of entries.values()) {
		if (info.renamed) deps.add(info.renamed);
		else if (info.workspace && workspaceAliases.has(info.depKey)) deps.add(workspaceAliases.get(info.depKey)!);
		else deps.add(info.depKey);
	}
	return { name, deps: [...deps].sort() };
}

/** Checks parsed manifests against ALLOWED_DEPS for every workspace crate edge. */
function dagViolations(manifests: CrateManifest[], allowed: Record<string, readonly string[]> = ALLOWED_DEPS): string[] {
	const workspace = new Set([...manifests.map((m) => m.name), ...Object.keys(allowed)]);
	const violations: string[] = [];
	const seen = new Set<string>();
	for (const { file, name, deps } of manifests) {
		seen.add(name);
		const permitted = allowed[name];
		if (!permitted) {
			violations.push(`${file}: crate "${name}" is missing from ALLOWED_DEPS in tests/repo/crate-dag.test.ts`);
			continue;
		}
		for (const dep of deps) {
			if (!workspace.has(dep)) continue;
			if (!permitted.includes(dep)) {
				violations.push(`${file}: ${name} must not depend on ${dep} (violates layer law in docs/architecture/02-layers-and-the-import-law.md)`);
			}
		}
	}
	for (const expected of Object.keys(allowed)) {
		if (!seen.has(expected)) violations.push(`ALLOWED_DEPS lists "${expected}", which has no Cargo.toml in [workspace].members`);
	}
	return violations;
}

function readWorkspace(): { manifests: CrateManifest[]; unlistedCrates: string[] } {
	const workspace = parseWorkspaceRoot(readFileSync(path.join(root, "Cargo.toml"), "utf-8"));
	const memberSet = new Set(workspace.members);
	const manifests = workspace.members
		.map((member) => {
			const file = `${member}/Cargo.toml`;
			const parsed = parseCargoManifest(readFileSync(path.join(root, file), "utf-8"), workspace.aliases);
			return { file, ...parsed };
		})
		.sort((a, b) => a.file.localeCompare(b.file));
	const cratesDir = path.join(root, "crates");
	const unlistedCrates = readdirSync(cratesDir, { withFileTypes: true })
		.filter((entry) => entry.isDirectory() && existsSync(path.join(cratesDir, entry.name, "Cargo.toml")))
		.map((entry) => `crates/${entry.name}`)
		.filter((member) => !memberSet.has(member))
		.sort();
	return { manifests, unlistedCrates };
}

describe("workspace crate dependency DAG", () => {
	it("enforces the layer law on every workspace member and leaves no crates/*/Cargo.toml unlisted", () => {
		const { manifests, unlistedCrates } = readWorkspace();
		assert.deepEqual(unlistedCrates, [], "Every crate under crates/ with a Cargo.toml must be listed in root Cargo.toml [workspace].members");
		assert.ok(manifests.length >= LAYER_ORDER.length, `expected at least ${LAYER_ORDER.length} crates, found ${manifests.length}`);
		assert.deepEqual(dagViolations(manifests), []);
	});

	it("keeps LAYER_ORDER strictly acyclic with respect to ALLOWED_DEPS", () => {
		const rank = new Map<string, number>(LAYER_ORDER.map((name, i) => [name, i]));
		assert.deepEqual([...Object.keys(ALLOWED_DEPS)].sort(), [...LAYER_ORDER].sort());
		for (const [crate, deps] of Object.entries(ALLOWED_DEPS)) {
			for (const dep of deps) {
				assert.ok(rank.get(dep)! < rank.get(crate)!, `${crate} depends on ${dep}, which is not earlier in LAYER_ORDER`);
			}
		}
	});

	it("parses workspace members and renamed workspace dependencies from root Cargo.toml", () => {
		const rootToml = [
			"[workspace]",
			"members = [",
			'\t"crates/base",',
			"\t'crates/runtime', # single-quoted",
			"]",
			"",
			"[workspace.dependencies]",
			'gs-base = { path = "crates/base" }',
			'sneaky_inline = { package = "gs-transcribe", path = "crates/transcribe" }',
			"",
			"[workspace.dependencies.sneaky_table]",
			"package = 'gs-web'",
			'path = "crates/web"',
		].join("\n");
		const parsed = parseWorkspaceRoot(rootToml);
		assert.deepEqual(parsed.members, ["crates/base", "crates/runtime"]);
		assert.deepEqual([...parsed.aliases.entries()].sort(), [
			["sneaky_inline", "gs-transcribe"],
			["sneaky_table", "gs-web"],
		]);
	});

	it("parses dependencies, build-dependencies, target tables, dotted keys, single quotes, and workspace renames while ignoring dev-dependencies", () => {
		const aliases = new Map([
			["ws_inline", "gs-transcribe"],
			["ws_table", "gs-web"],
		]);
		const sample = [
			'dependencies.gs-json.workspace = true',
			"",
			"[package]",
			"name = 'gs-runtime'",
			"",
			"[[bin]]",
			'name = "helper-bin"',
			"",
			"[dependencies]",
			"gs-base.workspace = true",
			'gs-core = { workspace = true, features = ["x"] } # trailing comment',
			"alias_single = { package = 'gs-media', path = '../media' }",
			"ws_inline.workspace = true",
			"ws_table = { workspace = true }",
			"# gs-pdf.workspace = true",
			"",
			"[build-dependencies]",
			"gs-files.workspace = true",
			"",
			"[target.'cfg(unix)']",
			"dependencies.gs-store.workspace = true",
			"build-dependencies.gs-search.workspace = true",
			"dev-dependencies.gs-pdf.workspace = true",
			"",
			"[dependencies.alias_table]",
			"package = 'gs-agent'",
			'path = "../agent"',
			"",
			"[dev-dependencies]",
			'gs-services = { workspace = true }',
			"",
			'[target.\'cfg(windows)\'.dev-dependencies]',
			"gs-app.workspace = true",
		].join("\n");
		assert.deepEqual(parseCargoManifest(sample, aliases), {
			name: "gs-runtime",
			deps: ["gs-agent", "gs-base", "gs-core", "gs-files", "gs-json", "gs-media", "gs-search", "gs-store", "gs-transcribe", "gs-web"],
		});
	});

	it("keeps same-named local aliases distinct across different dependency tables", () => {
		const aliases = new Map([["shared", "gs-transcribe"]]);
		const sample = [
			"[package]",
			'name = "gs-runtime"',
			"",
			"[dependencies]",
			"shared.workspace = true",
			"",
			"[build-dependencies]",
			'shared = { package = "other-crate", version = "1" }',
			"",
			'[target.\'cfg(unix)\'.dependencies]',
			'shared = { package = "gs-web", path = "../web" }',
			"",
			'[target.\'cfg(windows)\'.dependencies]',
			'shared = { package = "another-crate", version = "1" }',
		].join("\n");
		assert.deepEqual(parseCargoManifest(sample, aliases), {
			name: "gs-runtime",
			deps: ["another-crate", "gs-transcribe", "gs-web", "other-crate"],
		});
	});

	it("catches inverted crate edges and unlisted crates", () => {
		const fakeAllowed: Record<string, readonly string[]> = {
			"gs-base": [],
			"gs-web": ["gs-base"],
			"gs-transcribe": ["gs-base", "gs-web"],
			"gs-runtime": ["gs-base"],
		};
		const bad: CrateManifest[] = [
			{ file: "crates/base/Cargo.toml", name: "gs-base", deps: [] },
			{ file: "crates/web/Cargo.toml", name: "gs-web", deps: ["gs-base"] },
			{ file: "crates/transcribe/Cargo.toml", name: "gs-transcribe", deps: ["gs-base", "gs-web"] },
			{ file: "crates/runtime/Cargo.toml", name: "gs-runtime", deps: ["gs-base", "gs-transcribe", "gs-web"] },
			{ file: "crates/extra/Cargo.toml", name: "gs-extra", deps: ["gs-base"] },
		];
		const hits = dagViolations(bad, fakeAllowed);
		assert.equal(hits.length, 3, hits.join("\n"));
		assert.ok(hits.some((h) => h.includes("gs-runtime must not depend on gs-transcribe")));
		assert.ok(hits.some((h) => h.includes("gs-runtime must not depend on gs-web")));
		assert.ok(hits.some((h) => h.includes('crate "gs-extra" is missing from ALLOWED_DEPS')));
	});
});
