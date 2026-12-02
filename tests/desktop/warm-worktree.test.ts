import assert from "node:assert/strict";
import * as fs from "node:fs";
import * as os from "node:os";
import * as path from "node:path";
import { describe, it } from "node:test";
import { cloneList, warmestDebugFolder } from "../../scripts/warm-worktree.mjs";

/** A worktree whose debug build holds the app binary written at `mtimeMs`, or none when it is undefined. */
function worktreeAt(root: string, name: string, mtimeMs?: number) {
	const worktree = path.join(root, name);
	fs.mkdirSync(path.join(worktree, "target", "debug"), { recursive: true });
	if (mtimeMs !== undefined) {
		const binary = path.join(worktree, "target", "debug", "godspeed-app");
		fs.writeFileSync(binary, "x");
		fs.utimesSync(binary, mtimeMs / 1000, mtimeMs / 1000);
	}
	return worktree;
}

describe("warmestDebugFolder", () => {
	it("picks the other worktree whose app binary is newest, skipping busy ones and ones with no binary", () => {
		const root = fs.realpathSync(fs.mkdtempSync(path.join(os.tmpdir(), "warm-worktree-")));
		const now = Date.now();
		const fresh = path.join(root, "fresh");
		fs.mkdirSync(fresh);
		const old = worktreeAt(root, "old", now - 60_000);
		const newest = worktreeAt(root, "newest", now);
		const building = worktreeAt(root, "building", now + 60_000);
		const empty = worktreeAt(root, "empty");
		const worktrees = [fresh, old, newest, building, empty];
		const busy = new Set([path.join(building, "target")]);
		assert.equal(warmestDebugFolder(fresh, worktrees, busy), path.join(newest, "target", "debug"));
		assert.equal(warmestDebugFolder(fresh, [fresh, empty], busy), undefined);
		fs.rmSync(root, { recursive: true, force: true });
	});
});

describe("cloneList", () => {
	it("leaves out the incremental folder and the workspace's own packages' build folders", () => {
		const source = fs.realpathSync(fs.mkdtempSync(path.join(os.tmpdir(), "warm-clone-")));
		for (const dir of ["incremental/gs_app-1", "deps", "build/gs-app/abc", "build/gpui/def", "build/tokio/ghi", ".fingerprint"]) fs.mkdirSync(path.join(source, dir), { recursive: true });
		fs.writeFileSync(path.join(source, "godspeed-app"), "x");
		const list = cloneList(source, "/new", new Set(["gs-app"]))
			.map(({ from, to }) => `${path.relative(source, from)} -> ${to}`)
			.sort();
		assert.deepEqual(list, [".fingerprint -> /new", "build/gpui -> /new/build", "build/tokio -> /new/build", "deps -> /new", "godspeed-app -> /new"]);
		fs.rmSync(source, { recursive: true, force: true });
	});
});
