import assert from "node:assert/strict";
import { describe, it } from "node:test";
import { owningWorktree } from "../../scripts/worktree-builds.mjs";

describe("owningWorktree", () => {
	it("gives the innermost worktree, since the main checkout holds the others", () => {
		const worktrees = ["/repo", "/repo/.claude/worktrees/a"];
		assert.equal(owningWorktree("/repo/.claude/worktrees/a/crates/app", worktrees), "/repo/.claude/worktrees/a");
		assert.equal(owningWorktree("/repo/crates", worktrees), "/repo");
		assert.equal(owningWorktree("/elsewhere", worktrees), undefined);
	});
});
