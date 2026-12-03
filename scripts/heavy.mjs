/**
 * heavy.mjs: run a heavy job (a cargo build or test, `npm run check`, `npm run layout`) only when
 * no other heavy job runs on this Mac.
 *
 *   node scripts/heavy.mjs "CARGO_BUILD_JOBS=4 cargo test -p gs-app"
 *
 * Several agent panes share the Mac, and two heavy jobs at once have crashed it. The lock is the
 * folder `/tmp/godspeed-heavy.lock`, the one panes took by hand with `mkdir` before. Its
 * `owner.json` says which process holds it, in which folder, running what, since when. Waiting jobs
 * take turns in the order they started (a ticket each in `/tmp/godspeed-heavy.lock.queue`), and a
 * holder or a ticket whose process has ended is cleared, so a crashed job blocks no one. A lock
 * taken by hand has no `owner.json` and is never cleared: it is waited for.
 *
 * `npm run check`, `rust:check` and `layout` run through this script, so no pane has to remember
 * the lock for them. A job inside one that holds the lock (`check` runs `rust:check`) runs at once,
 * told by `GODSPEED_HEAVY_HELD`. Arguments after the command are added to it, quoted.
 */
import { spawn } from "node:child_process";
import * as fs from "node:fs";
import * as path from "node:path";
import { pathToFileURL } from "node:url";

const LOCK = "/tmp/godspeed-heavy.lock";
const POLL_MS = 2000;
const HELD = "GODSPEED_HEAVY_HELD";

/** @typedef {{ pid: number, folder: string, command: string, since: number }} Owner */

/** Whether a process with this id runs. EPERM means it runs as another user. @param {number} pid */
function alive(pid) {
	try {
		process.kill(pid, 0);
		return true;
	} catch (error) {
		return /** @type {NodeJS.ErrnoException} */ (error).code === "EPERM";
	}
}

/** The lock's owner, or null while its holder is between `mkdir` and writing the file, or for a lock taken by hand. @param {string} lock */
function readOwner(lock) {
	const file = path.join(lock, "owner.json");
	if (!fs.existsSync(file)) return null;
	try {
		return /** @type {Owner} */ (JSON.parse(fs.readFileSync(file, "utf8")));
	} catch {
		return null; // Read while the holder was still writing it.
	}
}

/** @param {string} lock */
const queueOf = (lock) => `${lock}.queue`;
/** @param {Owner} me */
const ticketOf = (me) => `${me.since}-${me.pid}`;

/** Puts `me` in line for the lock. @param {string} lock @param {Owner} me */
export function joinLine(lock, me) {
	fs.mkdirSync(queueOf(lock), { recursive: true });
	fs.writeFileSync(path.join(queueOf(lock), ticketOf(me)), "");
}

/** The first ticket in line whose process still runs; tickets of ended processes are removed. @param {string} lock */
function firstInLine(lock) {
	const live = [];
	for (const name of fs.readdirSync(queueOf(lock))) {
		const [since, pid] = name.split("-").map(Number);
		if (alive(pid)) live.push({ name, since, pid });
		else fs.rmSync(path.join(queueOf(lock), name), { force: true });
	}
	live.sort((a, b) => a.since - b.since || a.pid - b.pid);
	return live[0]?.name;
}

/** Removes the lock when its owner's process has ended. A second folder keeps two waiters from clearing it at once. @param {string} lock */
function clearIfHolderEnded(lock) {
	const owner = readOwner(lock);
	if (!owner || alive(owner.pid)) return;
	const clearing = `${lock}.clearing`;
	try {
		fs.mkdirSync(clearing);
	} catch (error) {
		if (/** @type {NodeJS.ErrnoException} */ (error).code === "EEXIST") return;
		throw error;
	}
	try {
		const again = readOwner(lock);
		if (again && !alive(again.pid)) fs.rmSync(lock, { recursive: true, force: true });
	} finally {
		fs.rmdirSync(clearing);
	}
}

/** Who holds the lock, in words. @param {Owner | null} owner */
function describe(owner) {
	if (!owner) return "a lock taken by hand (no owner.json)";
	const minutes = Math.round((Date.now() - owner.since) / 60000);
	return `"${owner.command}" in ${owner.folder}, running ${minutes} min`;
}

/**
 * Takes the lock for `me` when it is free and `me` is first in line. Returns true when taken, else
 * what `me` waits for. `me` must have joined the line.
 * @param {string} lock @param {Owner} me
 * @returns {true | string}
 */
export function tryTake(lock, me) {
	clearIfHolderEnded(lock);
	const first = firstInLine(lock);
	if (first !== ticketOf(me)) return `an earlier job in line (${first})`;
	try {
		fs.mkdirSync(lock);
	} catch (error) {
		if (/** @type {NodeJS.ErrnoException} */ (error).code !== "EEXIST") throw error;
		return describe(readOwner(lock));
	}
	fs.writeFileSync(path.join(lock, "owner.json"), JSON.stringify(me));
	fs.rmSync(path.join(queueOf(lock), ticketOf(me)), { force: true });
	return true;
}

/** Frees the lock if `me` holds it. @param {string} lock @param {Owner} me */
export function release(lock, me) {
	if (readOwner(lock)?.pid !== me.pid) return;
	fs.rmSync(lock, { recursive: true, force: true });
}

/** The shell command: the first argument as written, then the others quoted. @param {string[]} args */
export function commandOf(args) {
	return [args[0], ...args.slice(1).map((arg) => `'${arg.replaceAll("'", "'\\''")}'`)].join(" ");
}

/** Runs `command` in a shell with the lock marked held, and exits with its code once `done` ran. @param {string} command @param {() => void} done */
function run(command, done) {
	const child = spawn("/bin/sh", ["-c", command], { stdio: "inherit", env: { ...process.env, [HELD]: "1" } });
	for (const signal of /** @type {const} */ (["SIGINT", "SIGTERM", "SIGHUP"])) process.on(signal, () => child.kill(signal));
	child.on("exit", (code) => {
		done();
		process.exit(code ?? 1);
	});
}

async function main() {
	if (!process.argv[2]) {
		console.error('heavy: give the command, for example: node scripts/heavy.mjs "cargo test -p gs-app"');
		process.exit(2);
	}
	const command = commandOf(process.argv.slice(2));
	if (process.env[HELD]) return run(command, () => {});
	/** @type {Owner} */
	const me = { pid: process.pid, folder: process.cwd(), command, since: Date.now() };
	joinLine(LOCK, me);
	let said = "";
	for (let taken = tryTake(LOCK, me); taken !== true; taken = tryTake(LOCK, me)) {
		if (taken !== said) console.error(`heavy: waiting for ${taken}`);
		said = taken;
		await new Promise((resolve) => setTimeout(resolve, POLL_MS));
	}
	run(command, () => release(LOCK, me));
}

if (import.meta.url === pathToFileURL(process.argv[1]).href) await main();
