import { describe, it } from "node:test";
import assert from "node:assert/strict";
import fs from "node:fs";
import path from "node:path";
import { appCodeWithStrings, appSources } from "./rust-source.ts";

const ROOT = path.resolve(import.meta.dirname, "../..");
const START_RS = path.join(ROOT, "crates/app/src/start.rs");

const DIRECT_SPAWN = [
	/\bCommand::new\(\s*"(?:claude|codex)"/,
	/\bCommand::new\(\s*"node"\s*\)[\s\S]{0,120}claude-helper/,
];

function findDirectSpawns(source: string, code?: string): string[] {
	const production = appCodeWithStrings(source, code);
	const hits: string[] = [];
	for (const pattern of DIRECT_SPAWN) {
		if (pattern.test(production)) hits.push(pattern.source);
	}
	return hits;
}

function checkStartGuard(source: string): string[] {
	const production = appCodeWithStrings(source);
	const missing: string[] = [];
	for (const required of ["guard(&paths.data", "guard(Path::new(&folder)", "Library/Application Support/godspeed", "account_home"]) {
		if (!production.includes(required)) missing.push(required);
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
		for (const { file, text, code } of appSources()) {
			if (!file.startsWith("crates/app/src/")) continue;
			const hits = findDirectSpawns(text, code);
			for (const hit of hits) violations.push(`${file}: ${hit}`);
		}
		assert.deepEqual(violations, [], `Direct agent spawns found in crates/app:\n${violations.join("\n")}`);
	});

	it("catches a missing guard, commented-out guard, and direct spawns past top-of-file test items", () => {
		assert.ok(checkStartGuard("fn start() {}").length > 0);
		const commentedGuard = [
			"// guard(&paths.data);",
			"// guard(Path::new(&folder));",
			"// Library/Application Support/godspeed",
			"// account_home",
			"fn start() {}",
		].join("\n");
		assert.equal(checkStartGuard(commentedGuard).length, 4);
		assert.ok(findDirectSpawns('let _ = Command::new("claude").spawn();').length > 0);
		assert.ok(findDirectSpawns('let _ = Command::new("codex").spawn();').length > 0);
		assert.deepEqual(findDirectSpawns('let _ = Command::new("open").spawn();'), []);
		const testThenProd = [
			"#[cfg(test)]",
			"fn helper() {}",
			'fn real() { let _ = Command::new("claude").spawn(); }',
		].join("\n");
		assert.ok(findDirectSpawns(testThenProd).length > 0);
		const onlyInTest = [
			"#[cfg(test)]",
			'fn helper() { let _ = Command::new("claude").spawn(); }',
			'fn real() { let _ = Command::new("open").spawn(); }',
		].join("\n");
		assert.deepEqual(findDirectSpawns(onlyInTest), []);
	});
});
