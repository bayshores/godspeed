/**
 * prune-builds.mjs: delete old build copies of godspeed's own crates in every worktree.
 *
 *   node scripts/prune-builds.mjs     (npm run prune)
 *
 * Since Rust 1.100, cargo keeps each build of a crate in its own folder,
 * `target/<profile>/build/<package>/<hash>/`, and never removes the old ones: every rebuild of
 * the app leaves about 1.4 GB behind. Each folder's `fingerprint` names the kind of build it holds
 * (the library, its tests, one test file). For the workspace's own packages, this keeps the
 * newest folder of each kind, which is the one cargo uses, and removes older ones where nothing
 * was written for a day. Cargo builds one again if it is ever needed.
 * Libraries from crates.io are left alone, since they rarely change and take long to rebuild.
 * A worktree where cargo is running is skipped, so no build loses files it is using. The check
 * runs again just before each worktree, so a build started during the prune is seen too.
 */
import { execFileSync, spawnSync } from "node:child_process";
import * as fs from "node:fs";
import * as path from "node:path";
import { pathToFileURL } from "node:url";

const ROOT = path.resolve(import.meta.dirname, "..");
const DAY_MS = 24 * 60 * 60 * 1000;

/** Package names of the workspace's own crates: the `name` under `[package]` in `crates/*\/Cargo.toml`. @param {string} root */
function ownPackages(root) {
	const names = new Set();
	for (const crate of fs.readdirSync(path.join(root, "crates"))) {
		const manifest = path.join(root, "crates", crate, "Cargo.toml");
		if (!fs.existsSync(manifest)) continue;
		const name = /^\[package\][^[]*?^name\s*=\s*"([^"]+)"/m.exec(fs.readFileSync(manifest, "utf8"));
		if (name) names.add(name[1]);
	}
	return names;
}

/** Newest write time of any file under a folder, or 0 when it holds none. @param {string} dir */
function newestWrite(dir) {
	let newest = 0;
	for (const entry of fs.readdirSync(dir, { recursive: true, withFileTypes: true })) {
		if (entry.isFile()) newest = Math.max(newest, fs.statSync(path.join(entry.parentPath, entry.name)).mtimeMs);
	}
	return newest;
}

/** The kind of build a `build/<package>/<hash>` folder holds, from its fingerprint's file names. @param {string} folder */
function buildKind(folder) {
	const fingerprint = path.join(folder, "fingerprint");
	if (!fs.existsSync(fingerprint)) return "";
	return fs.readdirSync(fingerprint).filter((name) => name !== "invoked.timestamp").sort().join(" ");
}

/**
 * The `build/<package>/<hash>` folders of `packages` under a target folder that are not the
 * newest of their kind and where nothing was written since `cutoffMs`. Looks in `target/<profile>/build` and `target/<triple>/<profile>/build`.
 * @param {string} target @param {Set<string>} packages @param {number} cutoffMs
 */
export function staleBuildFolders(target, packages, cutoffMs) {
	const buildDirs = [];
	for (const first of fs.readdirSync(target, { withFileTypes: true })) {
		if (!first.isDirectory()) continue;
		const firstPath = path.join(target, first.name);
		if (fs.existsSync(path.join(firstPath, "build"))) buildDirs.push(path.join(firstPath, "build"));
		for (const second of fs.readdirSync(firstPath, { withFileTypes: true })) {
			const nested = path.join(firstPath, second.name, "build");
			if (second.isDirectory() && fs.existsSync(nested)) buildDirs.push(nested);
		}
	}
	const stale = [];
	for (const build of buildDirs) {
		for (const pkg of fs.readdirSync(build)) {
			if (!packages.has(pkg)) continue;
			/** @type {Map<string, { folder: string, written: number }[]>} */
			const byKind = new Map();
			for (const hash of fs.readdirSync(path.join(build, pkg), { withFileTypes: true })) {
				if (!hash.isDirectory()) continue;
				const folder = path.join(build, pkg, hash.name);
				const kind = buildKind(folder);
				byKind.set(kind, [...(byKind.get(kind) ?? []), { folder, written: newestWrite(folder) }]);
			}
			for (const copies of byKind.values()) {
				copies.sort((a, b) => b.written - a.written);
				for (const copy of copies.slice(1)) if (copy.written < cutoffMs) stale.push(copy.folder);
			}
		}
	}
	return stale;
}

/** Folders cargo is running in right now. */
function cargoFolders() {
	const lsof = spawnSync("lsof", ["-a", "-c", "cargo", "-d", "cwd", "-Fn"], { encoding: "utf8" });
	// lsof exits 1 when no cargo runs; any other failure means we cannot tell, so stop.
	if (lsof.status === 1 && lsof.stdout === "") return [];
	if (lsof.status !== 0) throw new Error(`prune-builds: lsof failed: ${lsof.stderr}`);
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

/** Bytes freed by deleting a folder: a file hard-linked elsewhere (cargo links the current binary into `target/debug`) frees nothing. @param {string} dir */
function sizeOf(dir) {
	let bytes = 0;
	for (const entry of fs.readdirSync(dir, { recursive: true, withFileTypes: true })) {
		if (!entry.isFile()) continue;
		const stat = fs.statSync(path.join(entry.parentPath, entry.name));
		if (stat.nlink === 1) bytes += stat.size;
	}
	return bytes;
}

function main() {
	const worktrees = execFileSync("git", ["-C", ROOT, "worktree", "list", "--porcelain"], { encoding: "utf8" })
		.split("\n").filter((line) => line.startsWith("worktree ")).map((line) => line.slice("worktree ".length));
	const packages = ownPackages(ROOT);
	// A target folder shared through a symlink is busy when cargo runs in any worktree using it.
	const busyTargets = () => {
		const busy = new Set();
		for (const dir of cargoFolders()) {
			const owner = owningWorktree(dir, worktrees);
			if (owner && fs.existsSync(path.join(owner, "target"))) busy.add(fs.realpathSync(path.join(owner, "target")));
		}
		return busy;
	};
	const cutoffMs = Date.now() - DAY_MS;
	const seen = new Set();
	let freed = 0;
	for (const worktree of worktrees) {
		const link = path.join(worktree, "target");
		if (!fs.existsSync(link)) continue;
		const target = fs.realpathSync(link);
		if (seen.has(target)) continue;
		seen.add(target);
		if (busyTargets().has(target)) {
			console.log(`skipped ${worktree}: cargo is running there`);
			continue;
		}
		let bytes = 0;
		const stale = staleBuildFolders(target, packages, cutoffMs);
		for (const folder of stale) {
			bytes += sizeOf(folder);
			fs.rmSync(folder, { recursive: true, force: true });
		}
		if (stale.length > 0) console.log(`${worktree}: removed ${stale.length} old build folders, ${(bytes / 1e9).toFixed(1)} GB`);
		freed += bytes;
	}
	console.log(`Freed ${(freed / 1e9).toFixed(1)} GB.`);
}

if (import.meta.url === pathToFileURL(process.argv[1]).href) main();
