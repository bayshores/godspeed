import { describe, it } from "node:test";
import assert from "node:assert/strict";
import fs from "node:fs";
import path from "node:path";

const ROOT = path.resolve(import.meta.dirname, "../..");
const APP_SRC = path.join(ROOT, "crates/app/src");
const START_RS = path.join(APP_SRC, "start.rs");

const DIRECT_SPAWN = [
	/\bCommand::new\(\s*"(?:claude|codex)"/,
	/\bCommand::new\(\s*"node"\s*\)[\s\S]{0,120}claude-helper/,
];

function rustFiles(dir: string): string[] {
	const out: string[] = [];
	for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
		const full = path.join(dir, entry.name);
		if (entry.isDirectory()) out.push(...rustFiles(full));
		else if (entry.isFile() && entry.name.endsWith(".rs")) out.push(full);
	}
	return out;
}

function findDirectSpawns(source: string): string[] {
	const stripped = source.split("#[cfg(test)]")[0] ?? source;
	const hits: string[] = [];
	for (const pattern of DIRECT_SPAWN) {
		if (pattern.test(stripped)) hits.push(pattern.source);
	}
	return hits;
}

function checkStartGuard(source: string): string[] {
	const stripped = source.split("#[cfg(test)]")[0] ?? source;
	const missing: string[] = [];
	for (const required of ["guard(&paths.data", "guard(Path::new(&folder)", "Library/Application Support/godspeed", "account_home"]) {
		if (!stripped.includes(required)) missing.push(required);
	}
	return missing;
}

describe("gpui app folder guard and agent boundary", () => {
	it("guards both the real data folder and godspeed folder in crates/app/src/start.rs", () => {
		const source = fs.readFileSync(START_RS, "utf8");
		const missing = checkStartGuard(source);
		assert.deepEqual(missing, [], `start.rs is missing real-folder guard pieces: ${missing.join(", ")}`);
	});

	it("never spawns claude or codex directly from crates/app outside gs_services/gs_runtime", () => {
		const violations: string[] = [];
		for (const file of rustFiles(APP_SRC)) {
			const rel = path.relative(ROOT, file);
			const hits = findDirectSpawns(fs.readFileSync(file, "utf8"));
			for (const hit of hits) violations.push(`${rel}: ${hit}`);
		}
		assert.deepEqual(violations, [], `Direct agent spawns found in crates/app:\n${violations.join("\n")}`);
	});

	it("catches a missing guard and a direct spawn on made-up text", () => {
		assert.ok(checkStartGuard("fn start() {}").length > 0);
		assert.ok(findDirectSpawns('let _ = Command::new("claude").spawn();').length > 0);
		assert.ok(findDirectSpawns('let _ = Command::new("codex").spawn();').length > 0);
		assert.deepEqual(findDirectSpawns('let _ = Command::new("open").spawn();'), []);
	});
});
