/**
 * worktree-builds.mjs: the worktrees of this repo and which build folders cargo is using, shared by
 * prune-builds.mjs and warm-worktree.mjs.
 */
import { execFileSync, spawnSync } from "node:child_process";
import * as fs from "node:fs";
import * as path from "node:path";

/** Every worktree's folder, the main checkout first. @param {string} root */
export function listWorktrees(root) {
	return execFileSync("git", ["-C", root, "worktree", "list", "--porcelain"], { encoding: "utf8" })
		.split("\n").filter((line) => line.startsWith("worktree ")).map((line) => line.slice("worktree ".length));
}

/** Package names of the workspace's own crates: the `name` under `[package]` in `crates/*\/Cargo.toml`. @param {string} root */
export function ownPackages(root) {
	const names = new Set();
	for (const crate of fs.readdirSync(path.join(root, "crates"))) {
		const manifest = path.join(root, "crates", crate, "Cargo.toml");
		if (!fs.existsSync(manifest)) continue;
		const name = /^\[package\][^[]*?^name\s*=\s*"([^"]+)"/m.exec(fs.readFileSync(manifest, "utf8"));
		if (name) names.add(name[1]);
	}
	return names;
}

/** Folders cargo is running in right now. */
function cargoFolders() {
	const lsof = spawnSync("lsof", ["-a", "-c", "cargo", "-d", "cwd", "-Fn"], { encoding: "utf8" });
	// lsof exits 1 when no cargo runs; any other failure means we cannot tell, so stop.
	if (lsof.status === 1 && lsof.stdout === "") return [];
	if (lsof.status !== 0) throw new Error(`worktree-builds: lsof failed: ${lsof.stderr}`);
	return lsof.stdout.split("\n").filter((line) => line.startsWith("n")).map((line) => line.slice(1));
}

/**
 * The worktree a folder belongs to: the longest worktree path holding it. The main checkout
 * holds the others under `.claude/worktrees`, so the first match is not enough.
 * @param {string} dir @param {string[]} worktrees
 */
export function owningWorktree(dir, worktrees) {
	return worktrees
		.filter((worktree) => dir === worktree || dir.startsWith(worktree + path.sep))
		.sort((a, b) => b.length - a.length)[0];
}

/**
 * The real paths of the build folders cargo is building in now. A folder shared through a symlink
 * is busy when cargo runs in any worktree using it. @param {string[]} worktrees
 */
export function busyTargets(worktrees) {
	const busy = new Set();
	for (const dir of cargoFolders()) {
		const owner = owningWorktree(dir, worktrees);
		if (owner && fs.existsSync(path.join(owner, "target"))) busy.add(fs.realpathSync(path.join(owner, "target")));
	}
	return busy;
}
