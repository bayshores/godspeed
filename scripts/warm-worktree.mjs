/**
 * warm-worktree.mjs: give a new worktree a copy of the warmest debug build, so its first build
 * reuses the libraries instead of compiling them all (about 20 minutes cold, about 4 warm).
 *
 *   node scripts/warm-worktree.mjs <new worktree>    (the post-checkout hook runs it)
 *
 * The copy is an APFS clone (`cp -c`): it takes no disk space until a build changes a file, and
 * each worktree keeps a folder of its own, so no build waits on or overwrites another's. It leaves
 * out what a new worktree rebuilds anyway, since cargo marks it with the worktree's own path: the
 * `incremental` folder and the build folders of godspeed's own packages.
 * The warmest build is the one whose app binary was written last. A folder cargo is building in
 * is skipped, since its files may be half written. The clone lands under a temporary name and is
 * renamed into place only if the worktree still has no debug build, so a build started meanwhile
 * keeps its own files. Mac only, as other systems have no `cp -c`.
 */
import { execFileSync } from "node:child_process";
import * as fs from "node:fs";
import * as path from "node:path";
import { pathToFileURL } from "node:url";
import { busyTargets, listWorktrees, ownPackages } from "./worktree-builds.mjs";

/**
 * The debug folder to clone: of the other worktrees' `target/debug` folders that hold the app
 * binary and are not busy, the one whose binary is newest.
 * @param {string} fresh @param {string[]} worktrees @param {Set<string>} busy
 */
export function warmestDebugFolder(fresh, worktrees, busy) {
	let best;
	for (const worktree of worktrees) {
		if (worktree === fresh) continue;
		const link = path.join(worktree, "target");
		if (!fs.existsSync(link) || busy.has(fs.realpathSync(link))) continue;
		const binary = path.join(link, "debug", "godspeed-app");
		if (!fs.existsSync(binary)) continue;
		const written = fs.statSync(binary).mtimeMs;
		if (!best || written > best.written) best = { folder: path.join(link, "debug"), written };
	}
	return best?.folder;
}

/**
 * What to clone from a debug folder: every entry but `incremental`, with `build` taken package by
 * package without the workspace's own. Each item is a source path and where it lands.
 * @param {string} source @param {string} destination @param {Set<string>} packages
 */
export function cloneList(source, destination, packages) {
	const items = [];
	for (const entry of fs.readdirSync(source)) {
		if (entry === "incremental") continue;
		if (entry !== "build") {
			items.push({ from: path.join(source, entry), to: destination });
			continue;
		}
		for (const pkg of fs.readdirSync(path.join(source, "build"))) {
			if (!packages.has(pkg)) items.push({ from: path.join(source, "build", pkg), to: path.join(destination, "build") });
		}
	}
	return items;
}

function main() {
	const fresh = path.resolve(process.argv[2] ?? "");
	if (process.platform !== "darwin") return;
	const debug = path.join(fresh, "target", "debug");
	if (fs.existsSync(debug)) return;
	const worktrees = listWorktrees(fresh);
	const source = warmestDebugFolder(fresh, worktrees, busyTargets(worktrees));
	if (!source) {
		console.log("warm-worktree: no built worktree to copy from");
		return;
	}
	const temporary = path.join(fresh, "target", "debug.warming");
	fs.mkdirSync(path.dirname(temporary), { recursive: true });
	/** @type {Map<string, string[]>} */
	const byDestination = new Map();
	for (const { from, to } of cloneList(source, temporary, ownPackages(fresh))) byDestination.set(to, [...(byDestination.get(to) ?? []), from]);
	for (const [to, froms] of byDestination) {
		fs.mkdirSync(to, { recursive: true });
		execFileSync("cp", ["-c", "-R", ...froms, to]);
	}
	if (fs.existsSync(debug)) {
		fs.rmSync(temporary, { recursive: true, force: true });
		console.log("warm-worktree: a build started first, so the copy was dropped");
		return;
	}
	fs.renameSync(temporary, debug);
	console.log(`warm-worktree: copied ${source}`);
}

if (import.meta.url === pathToFileURL(process.argv[1]).href) main();
