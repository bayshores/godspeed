import assert from "node:assert/strict";
import * as fs from "node:fs";
import * as os from "node:os";
import * as path from "node:path";
import { describe, it } from "node:test";
import { owningWorktree, staleBuildFolders } from "../../scripts/prune-builds.mjs";

const DAY_MS = 24 * 60 * 60 * 1000;

/** Writes a file and sets its write time. */
function writeAt(file: string, mtimeMs: number) {
	fs.mkdirSync(path.dirname(file), { recursive: true });
	fs.writeFileSync(file, "x");
	fs.utimesSync(file, mtimeMs / 1000, mtimeMs / 1000);
}

describe("staleBuildFolders", () => {
	it("picks only the workspace's own build folders where nothing was written since the cutoff", () => {
		const target = fs.mkdtempSync(path.join(os.tmpdir(), "prune-builds-"));
		const now = Date.now();
		writeAt(path.join(target, "debug/build/gs-app/old/out/lib.rlib"), now - 3 * DAY_MS);
		writeAt(path.join(target, "debug/build/gs-app/mixed/a"), now - 3 * DAY_MS);
		writeAt(path.join(target, "debug/build/gs-app/mixed/b"), now);
		writeAt(path.join(target, "debug/build/gs-app/new/lib.rlib"), now);
		writeAt(path.join(target, "debug/build/gpui-pre/old/lib.rlib"), now - 3 * DAY_MS);
		writeAt(path.join(target, "x86_64-apple-darwin/release/build/gs-core/old/lib.rlib"), now - 3 * DAY_MS);
		const stale = staleBuildFolders(target, new Set(["gs-app", "gs-core"]), now - DAY_MS)
			.map((folder) => path.relative(target, folder))
			.sort();
		assert.deepEqual(stale, ["debug/build/gs-app/old", "x86_64-apple-darwin/release/build/gs-core/old"]);
		fs.rmSync(target, { recursive: true, force: true });
	});
});

describe("owningWorktree", () => {
	it("gives the innermost worktree, since the main checkout holds the others", () => {
		const worktrees = ["/repo", "/repo/.claude/worktrees/a"];
		assert.equal(owningWorktree("/repo/.claude/worktrees/a/crates/app", worktrees), "/repo/.claude/worktrees/a");
		assert.equal(owningWorktree("/repo/crates", worktrees), "/repo");
		assert.equal(owningWorktree("/elsewhere", worktrees), undefined);
	});
});
