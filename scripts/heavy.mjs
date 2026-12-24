/**
 * heavy.mjs: run a heavy job (a cargo build or test, `npm run check`) only when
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
 * `npm run check` and `rust:check` run through this script. A job started inside the
 * holder's job (`check` runs `rust:check`) runs at once, told by `GODSPEED_HEAVY_HELD`.
 *
 * A job is stuck when no process of it starts or ends for `HEAVY_IDLE_MINUTES` (10 unless set; 0
 * turns this off) while it uses next to no CPU, or for twice as long whatever it uses: it is
 * sampled, stopped, and the lock is freed. What the job runs in another group, as `timeout` does with
 * its command, counts and is stopped with it while the job's own group runs, which the lock goes by.
 *
 * Outside CI, a job runs at lower CPU priority (`nice -n 10`) and defaults `CARGO_BUILD_JOBS` and
 * `RUST_TEST_THREADS` to 6 unless already set, leaving room for the rest of the Mac.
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
/** A stuck job (a deadlocked test sits at 0% CPU) would hold the lock for every pane until someone noticed. */
const IDLE_ENV = "HEAVY_IDLE_MINUTES";
const IDLE_MINUTES = 10;
/** A smaller share of one core than this is idle: a test that looks every few milliseconds for what never comes uses some. */
const IDLE_CPU_SHARE = 0.05;
/** A test that loops at full speed is never idle. A healthy test program ends well within this many idle limits. */
const BUSY_LIMITS = 2;
/** The exit code of a stopped stuck job, as `timeout` gives. */
const STUCK_EXIT = 124;
/** Outside CI, jobs run at lower priority and cap build and test threads so the Mac stays usable. */
const NICE = 10;
const DEFAULT_JOBS = "6";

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
	const { stdout } = spawnSync("ps", ["-o", "stat=,lstart=,command=", "-p", String(pid)], { encoding: "utf8" });
	// ps could not start, which says nothing of the process.
	if (stdout === null) return { stopped: false };
	const line = stdout.trim();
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

/** The idle limit in milliseconds, 0 when off. A value that is not a number of minutes ends the script. */
function idleLimitMs() {
	const text = process.env[IDLE_ENV] ?? "";
	const minutes = text === "" ? IDLE_MINUTES : Number(text);
	if (!Number.isFinite(minutes) || minutes < 0) {
		console.error(`heavy: ${IDLE_ENV} must be a number of minutes, or 0 to turn the idle limit off, not "${text}"`);
		process.exit(2);
	}
	return minutes * 60000;
}

/** CPU seconds from the `time` column of ps: `[days-][hours:]minutes:seconds`. @param {string} text */
function cpuSeconds(text) {
	const [days, clock] = text.includes("-") ? text.split("-") : ["0", text];
	return Number(days) * 86400 + clock.split(":").reduce((total, part) => total * 60 + Number(part), 0);
}

/**
 * Each running process of the job in `groups` and the CPU seconds it has used: those of its groups
 * and all they started. `groups` gains the group of each, so one is still found once what started
 * it has ended, and loses those that ended, whose ids other programs can get. Empty, with `groups`
 * as it was, when ps gives nothing, as on a Mac that can start no more processes.
 * @param {Set<number>} groups
 */
function jobCpu(groups) {
	const listed = (spawnSync("ps", ["-A", "-o", "pgid=,pid=,ppid=,time="], { encoding: "utf8" }).stdout ?? "").trim();
	if (!listed) return new Map();
	const all = listed.split("\n").map((line) => line.trim().split(/\s+/)).map(([pgid, pid, parent, time]) => ({ pgid: Number(pgid), pid: Number(pid), parent: Number(parent), time: time ?? "0" }));
	/** @type {Map<number, number>} */
	const used = new Map();
	for (let before = -1; used.size > before; ) {
		before = used.size;
		for (const { pgid, pid, parent, time } of all) {
			if (used.has(pid) || !(groups.has(pgid) || used.has(parent))) continue;
			used.set(pid, cpuSeconds(time));
			groups.add(pgid);
		}
	}
	for (const group of groups) if (!all.some(({ pgid }) => pgid === group)) groups.delete(group);
	return used;
}

/**
 * Sends `signal` to `group` and says whether that reached a process. ESRCH: it has ended. EPERM:
 * only exits its parent has not yet collected are left.
 * @param {number} group @param {NodeJS.Signals} signal
 */
function signalGroup(group, signal) {
	try {
		return process.kill(-group, signal);
	} catch (error) {
		const code = /** @type {NodeJS.ErrnoException} */ (error).code;
		if (code !== "ESRCH" && code !== "EPERM") throw error;
		return false;
	}
}

/**
 * Calls `stuck`, with why, once no process of the job in `groups` has started or ended for `limit`
 * milliseconds while it used less than IDLE_CPU_SHARE of a core, or for BUSY_LIMITS times `limit`
 * whatever it used. Time is counted in looks, so a Mac that slept with a job does not count its
 * sleep. Returns what stops the watch.
 * @param {Set<number>} groups @param {number} limit @param {(why: string) => void} stuck
 */
function watchIdle(groups, limit, stuck) {
	const every = Math.min(30000, limit / 10);
	let awake = 0;
	let since = 0;
	let sameSince = 0;
	// Empty, so the first look starts the count without a blocking ps call here.
	/** @type {Map<number, number>} */
	let start = new Map();
	const timer = setInterval(() => {
		const now = jobCpu(groups);
		// A look that saw nothing says nothing of the job.
		if (!now.size) return;
		awake += every;
		const same = now.size === start.size && [...now.keys()].every((pid) => start.has(pid));
		const used = same ? [...now].reduce((sum, [pid, cpu]) => sum + cpu - (start.get(pid) ?? 0), 0) : Infinity;
		if (!same) sameSince = awake;
		const isIdle = used < (limit / 1000) * IDLE_CPU_SHARE;
		if (!isIdle) {
			since = awake;
			start = now;
		}
		const isIdleTooLong = isIdle && awake - since >= limit;
		if (isIdleTooLong || awake - sameSince >= limit * BUSY_LIMITS) {
			clearInterval(timer);
			const minutes = (isIdleTooLong ? limit : limit * BUSY_LIMITS) / 60000;
			stuck(`${isIdleTooLong ? "used next to no CPU" : "ran"} for ${minutes} minutes with no process of it started or ended`);
		}
	}, every);
	return () => clearInterval(timer);
}

/**
 * Samples each process of a stuck job, stops the job and says so. `leftover`: the job's shell had
 * already ended by itself, and only what it left running was stuck. Returns false when the job
 * ended on its own while it was sampled.
 * @param {Set<number>} groups @param {string} why @param {boolean} leftover
 */
function stopStuck(groups, why, leftover) {
	// The samples only help to find the cause, so no failure here may keep the job from being stopped.
	let samples = `No samples could be taken ("sample" is a Mac tool).`;
	try {
		const folder = path.join(os.tmpdir(), "heavy-stuck", new Date().toISOString().replace(/[:.]/g, "-"));
		fs.mkdirSync(folder, { recursive: true });
		for (const pid of jobCpu(groups).keys()) {
			spawnSync("sample", [String(pid), "1", "-file", path.join(folder, `${pid}.txt`)], { stdio: "ignore", timeout: 120000 });
		}
		if (fs.readdirSync(folder).length) samples = `Samples of its processes are in ${folder}.`;
	} catch (error) {
		samples = `No samples could be taken: ${error}.`;
	}
	// None is reached when it ended on its own while it was sampled.
	if (![...groups].map((group) => signalGroup(group, "SIGKILL")).includes(true)) return false;
	const what = leftover
		? `heavy: the job ended by itself, but a process it left running ${why}, so that process was stopped to free the lock. The job's own exit code stands.`
		: `heavy: the job ${why}, so it was stuck and is stopped. It counts as not run: what it built or tested did not finish, so run it again.`;
	console.error(`${what} ${samples} ${IDLE_ENV}=<minutes> raises the limit for one job, and 0 turns it off.`);
	return true;
}

/**
 * Runs `command` in a shell, in a group of its own when `own` is set, and calls `done` once every
 * process of the job has ended. A job in its own group is stopped when it is stuck for `idle`
 * milliseconds (0: never).
 * @param {string} command @param {boolean} own @param {number} idle @param {(group: number) => void} started @param {() => void} done
 */
function run(command, own, idle, started, done) {
	const held = own ? String(process.pid) : process.env[HELD];
	const env = { ...process.env, [HELD]: held };
	const throttle = !process.env.CI;
	if (throttle) {
		if (!env.CARGO_BUILD_JOBS) env.CARGO_BUILD_JOBS = DEFAULT_JOBS;
		if (!env.RUST_TEST_THREADS) env.RUST_TEST_THREADS = DEFAULT_JOBS;
	}
	const lower = own && throttle;
	const child = spawn(
		lower ? "nice" : "/bin/sh",
		lower ? ["-n", String(NICE), "/bin/sh", "-c", command] : ["-c", command],
		{ stdio: "inherit", detached: own, env },
	);
	const group = own && child.pid ? child.pid : 0;
	const groups = new Set(group ? [group] : []);
	// Each group stopped with the job; it has ended once they have.
	const ends = new Set(groups);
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
			if (!group) return child.kill(signal);
			jobCpu(groups);
			// A group that is not reached ended between the signal and its exit event, which finishes up.
			for (const each of groups) if (signalGroup(each, signal)) ends.add(each);
		});
	}
	// shellEnded: set once the shell has exited. stuck: the job was stopped while its shell still ran.
	let shellEnded = false;
	let stuck = false;
	// Only after the signal listeners: one that arrives while they are swapped is lost.
	const stopWatching =
		group && idle
			? watchIdle(groups, idle, (why) => {
					stuck = stopStuck(groups, why, shellEnded) && !shellEnded;
					for (const each of groups) ends.add(each);
				})
			: () => {};
	child.on("exit", async (code, signal) => {
		shellEnded = true;
		const ended = Date.now();
		let told = false;
		while ([...ends].some((each) => reaches(-each))) {
			if (!told && Date.now() - ended > 5000) {
				const all = spawnSync("ps", ["-A", "-o", "pgid=,pid=,command="], { encoding: "utf8" }).stdout?.split("\n") ?? [];
				const left = all.filter((line) => ends.has(Number(line.trim().split(/\s+/)[0]))).join("\n");
				console.error(`heavy: the job ended; the lock waits for what it left running:\n${left}`);
				told = true;
			}
			await new Promise((resolve) => setTimeout(resolve, 200));
		}
		// Only now: a stuck process the shell left behind holds the lock too.
		stopWatching();
		done();
		process.exit(stuck ? STUCK_EXIT : exitCode(code, signal));
	});
}

/** Waits for `lock`, runs `command` holding it, and exits with the command's code. @param {string} lock @param {string} command */
export async function holdAndRun(lock, command) {
	const heldBy = Number(process.env[HELD]);
	const owner = readOwner(lock);
	// Inside the job, the lock is held for as long as its group runs, even if its holder was killed.
	if (heldBy && owner?.pid === heldBy && holds(owner)) return run(command, false, 0, () => {}, () => {});
	const idle = idleLimitMs();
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
	run(command, true, idle, (group) => recordGroup(lock, group), () => release(lock, me));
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
