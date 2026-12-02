/**
 * warm-worktree.mjs: give a new worktree a copy of the warmest debug build, so its first build
 * reuses the libraries instead of compiling them all (about 20 minutes cold, about 4 warm).
 *
 *   node scripts/warm-worktree.mjs <new worktree>    (the post-checkout hook runs it)
 *
 * The copy is an APFS clone (`cp -c`): it takes no disk space until a build changes a file, and
 * each worktree keeps a folder of its own, so no build waits on or overwrites another's. It leaves
 * out godspeed's own packages, which the new worktree rebuilds anyway (its files are newer than
 * the copied build), the `incremental` folder, the old layout's `deps` and `.fingerprint`, and the
 * built programs, so no tool finds another branch's program in the new worktree.
 * The source is a debug folder cargo is not building in, from a worktree with the same
 * Cargo.lock where there is one, else the one whose app binary was written last. The clone lands
 * under a temporary name and is renamed into place only when complete. Mac only, as other systems
 * have no `cp -c`.
 */
import { execFileSync } from "node:child_process";
import * as fs from "node:fs";
import * as path from "node:path";
import { pathToFileURL } from "node:url";
import { busyTargets, listWorktrees, ownPackages } from "./worktree-builds.mjs";

const LEFT_OUT = new Set(["incremental", "deps", ".fingerprint"]);

/** The text of a worktree's Cargo.lock, or "" when it has none. @param {string} worktree */
function lockfile(worktree) {
	const file = path.join(worktree, "Cargo.lock");
	return fs.existsSync(file) ? fs.readFileSync(file, "utf8") : "";
}

/**
 * The debug folder to clone: of the other worktrees' `target/debug` folders that hold the app
 * binary and are not busy, one whose worktree has the same Cargo.lock as `fresh` comes first;
 * among equals, the newest binary.
 * @param {string} fresh @param {string[]} worktrees @param {Set<string>} busy
 */
export function warmestDebugFolder(fresh, worktrees, busy) {
	const freshLock = lockfile(fresh);
	let best;
	for (const worktree of worktrees) {
		if (worktree === fresh) continue;
		const link = path.join(worktree, "target");
		if (!fs.existsSync(link) || busy.has(fs.realpathSync(link))) continue;
		const binary = path.join(link, "debug", "godspeed-app");
		if (!fs.existsSync(binary)) continue;
		const candidate = { folder: path.join(link, "debug"), sameLock: lockfile(worktree) === freshLock, written: fs.statSync(binary).mtimeMs };
		const better = !best || (candidate.sameLock !== best.sameLock ? candidate.sameLock : candidate.written > best.written);
		if (better) best = candidate;
	}
	return best?.folder;
}

/**
 * What to clone from a debug folder: its folders but those in LEFT_OUT, with `build` taken
 * package by package without the workspace's own (`build/<package>` and the old `build/<package>-<hash>`).
 * Each item is a source path and where it lands.
 * @param {string} source @param {string} destination @param {Set<string>} packages
 */
export function cloneList(source, destination, packages) {
	const own = (/** @type {string} */ name) => packages.has(name) || packages.has(name.replace(/-[0-9a-f]{16}$/, ""));
	const items = [];
	for (const entry of fs.readdirSync(source, { withFileTypes: true })) {
		if (!entry.isDirectory() || LEFT_OUT.has(entry.name)) continue;
		if (entry.name !== "build") {
			items.push({ from: path.join(source, entry.name), to: destination });
			continue;
		}
		for (const pkg of fs.readdirSync(path.join(source, "build"))) {
			if (!own(pkg)) items.push({ from: path.join(source, "build", pkg), to: path.join(destination, "build") });
		}
	}
	return items;
}

function main() {
	const fresh = path.resolve(process.argv[2] ?? "");
	// A worktree with no crates (an orphan branch, a sparse checkout) has nothing to build.
	if (process.platform !== "darwin" || !fs.existsSync(path.join(fresh, "crates"))) return;
	const debug = path.join(fresh, "target", "debug");
	if (fs.existsSync(debug)) return;
	const worktrees = listWorktrees(fresh);
	const source = warmestDebugFolder(fresh, worktrees, busyTargets(worktrees));
	if (!source) {
		console.log(`warm-worktree: no built worktree to copy into ${fresh}; its first build starts cold`);
		return;
	}
	console.log(`warm-worktree: copying the build from ${path.dirname(path.dirname(source))} (under a minute)`);
	const temporary = path.join(fresh, "target", "debug.warming");
	try {
		/** @type {Map<string, string[]>} */
		const byDestination = new Map();
		for (const { from, to } of cloneList(source, temporary, ownPackages(fresh))) byDestination.set(to, [...(byDestination.get(to) ?? []), from]);
		for (const [to, froms] of byDestination) {
			fs.mkdirSync(to, { recursive: true });
			execFileSync("cp", ["-c", "-R", ...froms, to]);
		}
		// A build that started in the source during the copy may have left half-written files in it.
		if (busyTargets(worktrees).has(fs.realpathSync(path.dirname(source)))) throw new Error("a build started in the source during the copy");
		fs.renameSync(temporary, debug);
	} catch (error) {
		fs.rmSync(temporary, { recursive: true, force: true });
		console.log(`warm-worktree: no copy for ${fresh}, its first build starts cold: ${error instanceof Error ? error.message : error}`);
	}
}

if (import.meta.url === pathToFileURL(process.argv[1]).href) main();
