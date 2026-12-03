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
 * `npm run check`, `rust:check`, `rust:check:shell` and `layout` run through this script. A job started inside the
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
const SIGNALS = /** @type {const} */ (["SIGINT", "SIGTERM", "SIGHUP", "SIGQUIT"]);
/** Below this much free disk, old build copies are pruned before a job (the disk has filled before). */
const PRUNE_BELOW_BYTES = 20e9;
/** A symlink's text holds at most 1023 bytes on a Mac. */
const OWNER_BYTES = 900;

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

/**
 * Whether `pid` is the heavy.mjs that joined the line or took the lock at `since`, and whether it is
 * stopped (Ctrl-Z). An id can be reused, so the process must run heavy.mjs and have started by then.
 * @param {number} pid @param {number} since
 * @returns {{ stopped: boolean } | null}
 */
function job(pid, since) {
	if (!reaches(pid)) return null;
	const line = spawnSync("ps", ["-o", "stat=,lstart=,command=", "-p", String(pid)], { encoding: "utf8" }).stdout.trim();
	const [stat, ...rest] = line.split(/\s+/);
	const started = Date.parse(rest.slice(0, 5).join(" "));
	if (!line || !rest.slice(5).join(" ").includes("heavy.mjs") || !(started <= since)) return null;
	return { stopped: stat.startsWith("T") };
}

/**
 * Whether the holder or anything its job started still runs. A group id is not checked against
 * reuse: a new group would need that id before any waiter looked, which is two seconds at most.
 * @param {Owner} owner
 */
const holds = (owner) => job(owner.pid, owner.since) !== null || (owner.group !== undefined && reaches(-owner.group));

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

/** Who a holder is, in words. @param {Owner | null | undefined} owner */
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

/**
 * The first ticket in line, `me`'s included, whose job runs and is not stopped. Tickets of ended
 * jobs on the way are removed; tickets after the first are not looked at.
 * @param {string} lock @param {Owner} me
 */
function firstInLine(lock, me) {
	const tickets = fs.readdirSync(queueOf(lock)).map((name) => {
		const [since, pid] = name.split("-").map(Number);
		return { name, since, pid };
	});
	tickets.sort((a, b) => a.since - b.since || a.pid - b.pid);
	for (const ticket of tickets) {
		if (ticket.name === ticketOf(me)) return ticket.name;
		const found = job(ticket.pid, ticket.since);
		if (!found) fs.rmSync(path.join(queueOf(lock), ticket.name), { force: true });
		else if (!found.stopped) return ticket.name;
	}
	return undefined;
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
	// Someone removed the queue by hand: join again rather than wait behind no one.
	if (!fs.existsSync(path.join(queueOf(lock), ticketOf(me)))) joinLine(lock, me);
	const first = firstInLine(lock, me);
	if (first !== ticketOf(me)) {
		const earlier = first && ticketOwner(lock, first);
		return `an earlier job in line, ${earlier ? describe(earlier) : "one still joining"}`;
	}
	const owner = readOwner(lock);
	if (owner === null || (owner && holds(owner))) return describe(owner);
	// Only the first in line clears a lock; reading it again keeps a lock just taken by another safe.
	if (owner && fs.readlinkSync(lock) === JSON.stringify(owner)) fs.unlinkSync(lock);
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
	fs.rmSync(fresh, { force: true });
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
	if (group) {
		try {
			started(group);
		} catch (error) {
			console.error(`heavy: could not record the job in the lock, so it is stopped: ${error}`);
			process.kill(-group, "SIGKILL");
			done();
			process.exit(1);
		}
	}
	for (const signal of SIGNALS) {
		process.removeAllListeners(signal);
		process.on(signal, () => {
			try {
				if (group) process.kill(-group, signal);
				else child.kill(signal);
			} catch (error) {
				// The job ended between the signal and its exit event; the exit event finishes up.
				if (/** @type {NodeJS.ErrnoException} */ (error).code !== "ESRCH") throw error;
			}
		});
	}
	child.on("exit", async (code, signal) => {
		const ended = Date.now();
		let told = false;
		while (group && reaches(-group)) {
			if (!told && Date.now() - ended > 5000) {
				const all = spawnSync("ps", ["-A", "-o", "pgid=,pid=,command="], { encoding: "utf8" }).stdout.split("\n");
				const left = all.filter((line) => Number(line.trim().split(/\s+/)[0]) === group).join("\n");
				console.error(`heavy: the job ended; the lock waits for what it left running:\n${left}`);
				told = true;
			}
			await new Promise((resolve) => setTimeout(resolve, 200));
		}
		done();
		process.exit(exitCode(code, signal));
	});
}

/** Waits for `lock`, runs `command` holding it, and exits with the command's code. @param {string} lock @param {string} command */
export async function holdAndRun(lock, command) {
	const heldBy = Number(process.env[HELD]);
	const owner = readOwner(lock);
	// Inside the job, the lock is held for as long as its group runs, even if its holder was killed.
	if (heldBy && owner?.pid === heldBy && holds(owner)) return run(command, false, () => {}, () => {});
	/** @type {Owner} */
	const me = { pid: process.pid, folder: process.cwd(), command, since: Date.now() };
	while (Buffer.byteLength(JSON.stringify({ ...me, group: process.pid })) > OWNER_BYTES) me.command = `${me.command.slice(0, -20)}…`;
	joinLine(lock, me);
	process.on("exit", () => leaveLine(lock, me));
	for (const signal of SIGNALS) process.on(signal, () => process.exit(exitCode(null, signal)));
	let said = "";
	for (let taken = tryTake(lock, me); taken !== true; taken = tryTake(lock, me)) {
		if (taken !== said) console.error(`heavy: waiting for ${taken}`);
		said = taken;
		await new Promise((resolve) => setTimeout(resolve, POLL_MS));
	}
	pruneIfDiskLow();
	run(command, true, (group) => recordGroup(lock, group), () => release(lock, me));
}

/** Runs prune-builds.mjs when the shared Mac is low on disk. CI machines start clean each run. */
function pruneIfDiskLow() {
	if (process.env.CI) return;
	const disk = fs.statfsSync(import.meta.dirname);
	const free = disk.bavail * disk.bsize;
	if (free >= PRUNE_BELOW_BYTES) return;
	console.error(`heavy: ${Math.round(free / 1e9)} GB free, so old build copies are pruned first`);
	const prune = spawnSync(process.execPath, [path.join(import.meta.dirname, "prune-builds.mjs")], { stdio: "inherit" });
	// The job still runs: pruning only frees space, and its own output says what went wrong.
	if (prune.status !== 0) console.error(`heavy: prune-builds.mjs failed (exit ${prune.status}); running the job anyway`);
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
	const command = process.argv[2];
	if (!command || process.argv.length > 3) {
		console.error('heavy: give the command as one quoted argument, for example: node scripts/heavy.mjs "cargo test -p gs-app"');
		process.exit(2);
	}
	await holdAndRun(LOCK, command);
}
