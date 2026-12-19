/**
 * The right column's `workspace_key` is the space's id, as it is in every other place the app
 * reads it (the open tab and file are kept under it). What the column keeps from frame to frame is
 * scoped to its chat by drawing it in the chat's own `chat:{id}` element namespace instead.
 */
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { describe, it } from "node:test";

const file = readFileSync(new URL("../../crates/app/src/frame/lesson_workspace.rs", import.meta.url), "utf-8");
/** The code the app builds, without the tests at the end of the file (`#[cfg(all(test, ...))]`). */
const source = file.split("#[cfg(all(test")[0]!;

describe("the right column's keys", () => {
	it("holds the space's id as its workspace key", () => {
		const keys = [...source.matchAll(/workspace_key:\s*([^,\n]+),/g)].map((found) => found[1]!.trim());
		assert.ok(keys.length >= 2, "the right column is built in two places");
		for (const key of keys) assert.equal(key, "progress_model.space.id.clone()");
	});

	it("is drawn in its chat's element namespace in each place", () => {
		const built = source.match(/right_workspace_column\(/g)?.length ?? 0;
		const scoped = source.match(/with_element_namespace\(chat\.clone\(\)/g)?.length ?? 0;
		assert.equal(built, 2, "the right column is built in two places");
		assert.equal(scoped, built, "each place draws the column in its chat's namespace");
	});
});
