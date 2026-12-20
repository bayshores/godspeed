import { describe, it } from "node:test";
import assert from "node:assert/strict";
import { appCodeWithStrings, appSources } from "./rust-source.ts";

const DIRECT_SPAWN = [
	/\bCommand::new\(\s*"(?:claude|codex|agy)"/,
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

describe("gpui app agent boundary", () => {
	it("never spawns claude, codex, or agy directly from crates/app outside gs_services/gs_runtime", () => {
		const violations: string[] = [];
		for (const { file, text, code } of appSources()) {
			if (!file.startsWith("crates/app/src/")) continue;
			const hits = findDirectSpawns(text, code);
			for (const hit of hits) violations.push(`${file}: ${hit}`);
		}
		assert.deepEqual(violations, [], `Direct agent spawns found in crates/app:\n${violations.join("\n")}`);
	});

	it("catches direct spawns past top-of-file test items and ignores test-only spawns", () => {
		assert.ok(findDirectSpawns('let _ = Command::new("claude").spawn();').length > 0);
		assert.ok(findDirectSpawns('let _ = Command::new("codex").spawn();').length > 0);
		assert.ok(findDirectSpawns('let _ = Command::new("agy").spawn();').length > 0);
		assert.ok(findDirectSpawns('let _ = Command::new("node").arg("claude-helper.mjs").spawn();').length > 0);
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
