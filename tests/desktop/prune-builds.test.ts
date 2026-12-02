import assert from "node:assert/strict";
import * as fs from "node:fs";
import * as os from "node:os";
import * as path from "node:path";
import { describe, it } from "node:test";
import { owningWorktree, staleBuildFolders } from "../../scripts/prune-builds.mjs";

const DAY_MS = 24 * 60 * 60 * 1000;

/** Writes a build copy of the given kind, with every file written at `mtimeMs`. */
function copyAt(folder: string, kind: string, mtimeMs: number) {
	for (const file of [`fingerprint/${kind}`, "out/lib.rlib"]) {
		const full = path.join(folder, file);
		fs.mkdirSync(path.dirname(full), { recursive: true });
		fs.writeFileSync(full, "x");
		fs.utimesSync(full, mtimeMs / 1000, mtimeMs / 1000);
	}
}

describe("staleBuildFolders", () => {
	it("keeps the newest copy of each kind and removes older copies of the workspace's own packages", () => {
		const target = fs.mkdtempSync(path.join(os.tmpdir(), "prune-builds-"));
		const now = Date.now();
		const old = now - 3 * DAY_MS;
		copyAt(path.join(target, "debug/build/gs-app/old"), "lib-gs_app", old);
		copyAt(path.join(target, "debug/build/gs-app/new"), "lib-gs_app", now);
		copyAt(path.join(target, "debug/build/gs-app/recent"), "lib-gs_app", now - DAY_MS / 2);
		copyAt(path.join(target, "debug/build/gs-app/old-test"), "test-lib-gs_app", old - DAY_MS);
		copyAt(path.join(target, "debug/build/gs-app/newer-test"), "test-lib-gs_app", old);
		copyAt(path.join(target, "debug/build/gpui-pre/old"), "lib-gpui", old);
		copyAt(path.join(target, "debug/build/gpui-pre/new"), "lib-gpui", now);
		copyAt(path.join(target, "x86_64-apple-darwin/release/build/gs-core/old"), "lib-gs_core", old);
		copyAt(path.join(target, "x86_64-apple-darwin/release/build/gs-core/new"), "lib-gs_core", now);
		const stale = staleBuildFolders(target, new Set(["gs-app", "gs-core"]), now - DAY_MS)
			.map((folder) => path.relative(target, folder))
			.sort();
		assert.deepEqual(stale, ["debug/build/gs-app/old", "debug/build/gs-app/old-test", "x86_64-apple-darwin/release/build/gs-core/old"]);
		fs.rmSync(target, { recursive: true, force: true });
	});

	it("keeps a package's only copy of a kind however old it is, since cargo still uses it", () => {
		const target = fs.mkdtempSync(path.join(os.tmpdir(), "prune-builds-"));
		copyAt(path.join(target, "debug/build/gs-json/only"), "lib-gs_json", Date.now() - 3 * DAY_MS);
		assert.deepEqual(staleBuildFolders(target, new Set(["gs-json"]), Date.now() - DAY_MS), []);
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
