/**
 * heavy.mjs: run a heavy job (a cargo build or test, `npm run check`, `npm run layout`) only when
 * no other heavy job runs on this Mac.
 *
 *   node scripts/heavy.mjs "CARGO_BUILD_JOBS=4 cargo test -p gs-app"
 *
 * Several agent panes share the Mac, and two heavy jobs at once have crashed it. The lock is
 * `/tmp/godspeed-heavy.lock`. This script makes it a link whose text is the holder (`readlink`
 * shows it), so it is taken in one step, never half written. A lock taken by hand
 * (`mkdir /tmp/godspeed-heavy.lock`) is a folder: it is waited for and never cleared.
 *
 * Waiting jobs take turns in the order they started, by a ticket each in
 * `/tmp/godspeed-heavy.lock.queue`. Only the first in line clears a lock, so no two jobs clear it
 * at once. A lock or ticket is cleared when no heavy.mjs process with its id runs (an id can be
 * reused by another program) and, for a lock, no process of the job's group runs: a cargo left
 * running by a killed holder keeps the lock held.
 *
 * `npm run check`, `rust:check` and `layout` run through this script. A job started inside the
 * holder's job (`check` runs `rust:check`) runs at once, told by `GODSPEED_HEAVY_HELD`.
 */
import { spawn, spawnSync } from "node:child_process";
import * as fs from "node:fs";
import * as os from "node:os";
import * as path from "node:path";
import { pathToFileURL } from "node:url";

const LOCK = "/tmp/godspeed-heavy.lock";
const POLL_MS = 2000;
const HELD = "GODSPEED_HEAVY_HELD";
const SIGNALS = /** @type {const} */ (["SIGINT", "SIGTERM", "SIGHUP"]);

/** @typedef {{ pid: number, group?: number, folder: string, command: string, since: number }} Owner */

/** Whether a signal reaches `target` (a process id, or minus a group id). EPERM: it runs as another user. @param {number} target */
function reaches(target) {
	try {
		process.kill(target, 0);
		return true;
	} catch (error) {
		return /** @type {NodeJS.ErrnoException} */ (error).code === "EPERM";
	}
}

/** Whether `pid` is a running heavy.mjs. @param {number} pid */
function isHeavy(pid) {
	if (!reaches(pid)) return false;
	return spawnSync("ps", ["-o", "command=", "-p", String(pid)], { encoding: "utf8" }).stdout.includes("heavy.mjs");
}

/** Whether the holder or anything its job started still runs. @param {Owner} owner */
const holds = (owner) => isHeavy(owner.pid) || (owner.group !== undefined && reaches(-owner.group));

/** The lock's holder: undefined when free, null when taken by hand. @param {string} lock @returns {Owner | null | undefined} */
function readOwner(lock) {
	let link;
	try {
		link = fs.readlinkSync(lock);
	} catch (error) {
		const code = /** @type {NodeJS.ErrnoException} */ (error).code;
		if (code === "ENOENT") return undefined;
		if (code === "EINVAL") return null; // A folder, made by hand.
		throw error;
	}
	return JSON.parse(link);
}

/** Who a holder or a waiting job is, in words. @param {Owner | null | undefined} owner */
function describe(owner) {
	if (!owner) return "a lock taken by hand (a folder, not a link)";
	const minutes = Math.round((Date.now() - owner.since) / 60000);
	return `"${owner.command}" in ${owner.folder}, for ${minutes} min`;
}

/** @param {string} lock */
const queueOf = (lock) => `${lock}.queue`;
/** @param {Owner} me */
const ticketOf = (me) => `${me.since}-${me.pid}`;

/** Puts `me` in line for the lock. @param {string} lock @param {Owner} me */
export function joinLine(lock, me) {
	fs.mkdirSync(queueOf(lock), { recursive: true });
	fs.writeFileSync(path.join(queueOf(lock), ticketOf(me)), JSON.stringify(me));
}

/** Takes `me` out of line. @param {string} lock @param {Owner} me */
function leaveLine(lock, me) {
	fs.rmSync(path.join(queueOf(lock), ticketOf(me)), { force: true });
}

/** The first ticket in line whose job still runs; tickets of ended jobs are removed. @param {string} lock */
function firstInLine(lock) {
	const live = [];
	for (const name of fs.readdirSync(queueOf(lock))) {
		const [since, pid] = name.split("-").map(Number);
		if (isHeavy(pid)) live.push({ name, since, pid });
		else fs.rmSync(path.join(queueOf(lock), name), { force: true });
	}
	live.sort((a, b) => a.since - b.since || a.pid - b.pid);
	return live[0]?.name;
}

/** The job a ticket stands for, or null while it is still being written. @param {string} lock @param {string} name */
function ticketOwner(lock, name) {
	try {
		return /** @type {Owner} */ (JSON.parse(fs.readFileSync(path.join(queueOf(lock), name), "utf8")));
	} catch {
		return null; // Read while its job was still writing it, or just after it left.
	}
}

/**
 * Takes the lock for `me` when `me` is first in line and the lock is free or its job has ended.
 * Returns true when taken, else what `me` waits for. `me` must have joined the line.
 * @param {string} lock @param {Owner} me
 * @returns {true | string}
 */
export function tryTake(lock, me) {
	const first = firstInLine(lock);
	if (first !== ticketOf(me)) return `an earlier job in line, ${describe(first ? ticketOwner(lock, first) : null)}`;
	const owner = readOwner(lock);
	if (owner === null || (owner && holds(owner))) return describe(owner);
	if (owner) fs.unlinkSync(lock);
	try {
		fs.symlinkSync(JSON.stringify({ ...me, since: Date.now() }), lock);
	} catch (error) {
		if (/** @type {NodeJS.ErrnoException} */ (error).code !== "EEXIST") throw error;
		return describe(readOwner(lock));
	}
	leaveLine(lock, me);
	return true;
}

/** Writes the group of the holder's job into the lock, so a holder killed alone keeps it held. @param {string} lock @param {number} group */
function recordGroup(lock, group) {
	const owner = readOwner(lock);
	if (!owner) return;
	const fresh = `${lock}.new-${process.pid}`;
	fs.symlinkSync(JSON.stringify({ ...owner, group }), fresh);
	fs.renameSync(fresh, lock);
}

/** Frees the lock if `me` holds it. @param {string} lock @param {Owner} me */
export function release(lock, me) {
	if (readOwner(lock)?.pid === me.pid) fs.unlinkSync(lock);
}

/** The exit code of a job: its own, or 128 and its signal's number as a shell gives. @param {number | null} code @param {NodeJS.Signals | null} signal */
const exitCode = (code, signal) => code ?? 128 + (signal ? os.constants.signals[signal] : 0);

/**
 * Runs `command` in a shell, in a group of its own when `own` is set, and calls `done` once every
 * process of the job has ended.
 * @param {string} command @param {boolean} own @param {(group: number) => void} started @param {() => void} done
 */
function run(command, own, started, done) {
	const held = own ? String(process.pid) : process.env[HELD];
	const child = spawn("/bin/sh", ["-c", command], { stdio: "inherit", detached: own, env: { ...process.env, [HELD]: held } });
	const group = own && child.pid ? child.pid : 0;
	if (group) started(group);
	for (const signal of SIGNALS) {
		process.removeAllListeners(signal);
		process.on(signal, () => (group ? process.kill(-group, signal) : child.kill(signal)));
	}
	child.on("exit", async (code, signal) => {
		while (group && reaches(-group)) await new Promise((resolve) => setTimeout(resolve, 200));
		done();
		process.exit(exitCode(code, signal));
	});
}

/** Waits for `lock`, runs `command` holding it, and exits with the command's code. @param {string} lock @param {string} command */
export async function holdAndRun(lock, command) {
	const heldBy = Number(process.env[HELD]);
	if (heldBy && readOwner(lock)?.pid === heldBy && isHeavy(heldBy)) return run(command, false, () => {}, () => {});
	/** @type {Owner} */
	const me = { pid: process.pid, folder: process.cwd(), command: command.slice(0, 300), since: Date.now() };
	joinLine(lock, me);
	process.on("exit", () => leaveLine(lock, me));
	for (const signal of SIGNALS) process.on(signal, () => process.exit(exitCode(null, signal)));
	let said = "";
	for (let taken = tryTake(lock, me); taken !== true; taken = tryTake(lock, me)) {
		if (taken !== said) console.error(`heavy: waiting for ${taken}`);
		said = taken;
		await new Promise((resolve) => setTimeout(resolve, POLL_MS));
	}
	run(command, true, (group) => recordGroup(lock, group), () => release(lock, me));
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
	const command = process.argv[2];
	if (!command || process.argv.length > 3) {
		console.error('heavy: give the command as one quoted argument, for example: node scripts/heavy.mjs "cargo test -p gs-app"');
		process.exit(2);
	}
	await holdAndRun(LOCK, command);
}
