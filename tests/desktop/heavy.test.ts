import assert from "node:assert/strict";
import { type ChildProcess, spawn, spawnSync } from "node:child_process";
import * as fs from "node:fs";
import * as os from "node:os";
import * as path from "node:path";
import { after, describe, it } from "node:test";
import { joinLine, release, tryTake } from "../../scripts/heavy.mjs";

const SCRIPT = path.resolve(import.meta.dirname, "../../scripts/heavy.mjs");
const folders: string[] = [];
const started: ChildProcess[] = [];

after(() => {
	for (const child of started) if (child.pid) spawnSync("kill", ["-9", `-${child.pid}`]);
	for (const folder of folders) fs.rmSync(folder, { recursive: true, force: true });
});

function freshLock() {
	const folder = fs.mkdtempSync(path.join(os.tmpdir(), "heavy-"));
	folders.push(folder);
	return path.join(folder, "lock");
}

/** A process id that has ended. */
function endedPid() {
	return Number(spawnSync("/bin/sh", ["-c", "echo $$"], { encoding: "utf8" }).stdout.trim());
}

/** A running process that counts as a heavy.mjs job, in a group of its own. */
function fakeJob() {
	const child = spawn("/bin/sh", ["-c", "sleep 60; :", "heavy.mjs"], { detached: true, stdio: "ignore" });
	started.push(child);
	return child.pid as number;
}

const owner = (pid: number, since: number, group?: number) => ({ pid, group, folder: "/somewhere", command: "cargo test", since });

function holdBy(lock: string, held: ReturnType<typeof owner>) {
	fs.symlinkSync(JSON.stringify(held), lock);
}

/**
 * Whether a process of the group still runs, as heavy.mjs reads it: EPERM counts as running, which
 * is also the answer for a moment while launchd clears a killed group's processes.
 */
function groupRuns(group: number) {
	try {
		process.kill(-group, 0);
		return true;
	} catch (error) {
		return (error as NodeJS.ErrnoException).code === "EPERM";
	}
}

async function until(test: () => boolean, ms = 5000) {
	for (const end = Date.now() + ms; Date.now() < end; await new Promise((resolve) => setTimeout(resolve, 50))) if (test()) return;
	assert.fail("timed out");
}

/** Starts a real job holding `lock` around `command`. */
function holder(lock: string, command: string) {
	const code = `import { holdAndRun } from ${JSON.stringify(SCRIPT)}; await holdAndRun(${JSON.stringify(lock)}, ${JSON.stringify(command)});`;
	const child = spawn(process.execPath, ["--input-type=module", "-e", code], { stdio: "ignore" });
	started.push(child);
	return child;
}

/** Whether the lock is there: it is a link to no file, which `existsSync` reads as missing. */
function taken(lock: string) {
	try {
		fs.lstatSync(lock);
		return true;
	} catch {
		return false;
	}
}

const groupOf = (lock: string) => JSON.parse(fs.readlinkSync(lock)).group as number | undefined;

/** Runs a real job holding `lock` around `command` with `env`, resolving with its exit code and stderr. */
function runJob(lock: string, command: string, env: NodeJS.ProcessEnv) {
	const code = `import { holdAndRun } from ${JSON.stringify(SCRIPT)}; await holdAndRun(${JSON.stringify(lock)}, ${JSON.stringify(command)});`;
	const child = spawn(process.execPath, ["--input-type=module", "-e", code], { stdio: ["ignore", "ignore", "pipe"], env });
	started.push(child);
	let printed = "";
	child.stderr?.on("data", (chunk) => (printed += chunk));
	// "close", not "exit": the job's last words may still be on their way after it exits.
	return new Promise<{ code: number | null; printed: string }>((resolve) => child.on("close", (code) => resolve({ code, printed })));
}

/**
 * Runs a real job holding `lock` around `command` with the idle limit `minutes` and `tmp` as its
 * temporary folder (a fresh one beside the lock unless given), and resolves with its exit code and
 * what it printed.
 */
async function idleRun(lock: string, command: string, minutes: string, tmp = path.join(path.dirname(lock), "tmp")) {
	if (!fs.existsSync(tmp)) fs.mkdirSync(tmp, { recursive: true });
	const result = await runJob(lock, command, { ...process.env, HEAVY_IDLE_MINUTES: minutes, TMPDIR: tmp });
	return { ...result, tmp };
}

/**
 * Waits for `ran`, the run of the job whose group is `group`, and says whether that group outlived
 * heavy.mjs. One that did (a failing test) is killed at once: it still runs, so its id is still its
 * own, and no id that has ended is ever signalled.
 */
async function finish(ran: ReturnType<typeof idleRun>, group: number) {
	const result = await ran;
	const outlived = groupRuns(group);
	try {
		if (outlived) process.kill(-group, "SIGKILL");
	} catch {
		// It ended between the look and the kill, which is all the kill was for.
	}
	return { ...result, outlived };
}

/** A command that runs `command` in a group of its own, as `timeout` does, and writes that group to `out`. */
function inOwnGroup(command: string, out: string) {
	const code = `const { spawn } = require("node:child_process"); const child = spawn("/bin/sh", ["-c", ${JSON.stringify(command)}], { detached: true, stdio: "ignore" }); require("node:fs").writeFileSync(${JSON.stringify(out)}, String(child.pid)); child.on("exit", (code) => process.exit(code));`;
	return `${JSON.stringify(process.execPath)} -e '${code}'`;
}

/** A command that keeps one CPU busy for four seconds without starting any other process. */
const BUSY = `${JSON.stringify(process.execPath)} -e 'const end = Date.now() + 4000; while (Date.now() < end);'`;

describe("heavy lock", { concurrency: true }, () => {
	it("takes a free lock as a link naming its holder, and frees it on release", () => {
		const lock = freshLock();
		const me = owner(fakeJob(), Date.now());
		joinLine(lock, me);
		assert.equal(tryTake(lock, me), true);
		assert.equal(JSON.parse(fs.readlinkSync(lock)).pid, me.pid);
		release(lock, me);
		assert.equal(taken(lock), false);
	});

	it("waits for a holder that runs, and says who it is", () => {
		const lock = freshLock();
		holdBy(lock, owner(fakeJob(), Date.now()));
		const me = owner(fakeJob(), 1);
		joinLine(lock, me);
		assert.match(String(tryTake(lock, me)), /"cargo test" in \/somewhere/);
	});

	it("clears a lock whose holder and job have ended", () => {
		const lock = freshLock();
		holdBy(lock, owner(endedPid(), 1, endedPid()));
		const me = owner(fakeJob(), 2);
		joinLine(lock, me);
		assert.equal(tryTake(lock, me), true);
	});

	it("keeps a lock held while its job's group runs, though the holder ended", () => {
		const lock = freshLock();
		holdBy(lock, owner(endedPid(), 1, fakeJob()));
		const me = owner(fakeJob(), 2);
		joinLine(lock, me);
		assert.match(String(tryTake(lock, me)), /"cargo test"/);
	});

	it("never clears a lock taken by hand, which is a folder", () => {
		const lock = freshLock();
		fs.mkdirSync(lock);
		const me = owner(fakeJob(), 1);
		joinLine(lock, me);
		assert.match(String(tryTake(lock, me)), /taken by hand/);
		assert.equal(fs.statSync(lock).isDirectory(), true);
	});

	it("lets the job that started waiting first go first, skipping ended ones, and names it", () => {
		const lock = freshLock();
		const [first, second] = [fakeJob(), fakeJob()];
		const now = Date.now();
		const earlier = owner(first, now);
		const me = owner(second, now + 1);
		joinLine(lock, owner(endedPid(), now - 1));
		joinLine(lock, earlier);
		joinLine(lock, me);
		assert.match(String(tryTake(lock, me)), /earlier job in line, "cargo test" in \/somewhere/);
		assert.equal(tryTake(lock, earlier), true);
		release(lock, earlier);
		assert.equal(tryTake(lock, me), true);
	});

	it("stops the whole job before freeing the lock when the holder is stopped", async () => {
		const lock = freshLock();
		const job = holder(lock, "sleep 30; :");
		await until(() => taken(lock) && groupOf(lock) !== undefined);
		const group = groupOf(lock) as number;
		job.kill("SIGTERM");
		await until(() => !taken(lock));
		assert.equal(groupRuns(group), false);
	});

	it("stops what the job runs in a group of its own too when the holder is stopped", async () => {
		const lock = freshLock();
		const out = path.join(path.dirname(lock), "group");
		const job = holder(lock, inOwnGroup("sleep 30; :", out));
		await until(() => fs.existsSync(out) && fs.readFileSync(out, "utf8") !== "");
		job.kill("SIGTERM");
		await until(() => !taken(lock));
		assert.equal(groupRuns(Number(fs.readFileSync(out, "utf8"))), false);
	});

	it("keeps the lock held while the job of a holder killed alone still runs", async () => {
		const lock = freshLock();
		const job = holder(lock, "sleep 30; :");
		await until(() => taken(lock) && groupOf(lock) !== undefined);
		const group = groupOf(lock) as number;
		job.kill("SIGKILL");
		await until(() => job.exitCode !== null || job.signalCode !== null);
		const me = owner(fakeJob(), Date.now());
		joinLine(lock, me);
		assert.notEqual(tryTake(lock, me), true);
		process.kill(-group, "SIGKILL");
		await until(() => !groupRuns(group));
		assert.equal(tryTake(lock, me), true);
	});

	it("drops a ticket whose id a later process took, though that process is a heavy.mjs too", () => {
		const lock = freshLock();
		const reused = fakeJob();
		const me = owner(fakeJob(), Date.now());
		joinLine(lock, owner(reused, 1));
		joinLine(lock, me);
		assert.equal(tryTake(lock, me), true);
	});

	it("joins the line again when its ticket was removed by hand", () => {
		const lock = freshLock();
		const me = owner(fakeJob(), Date.now());
		joinLine(lock, me);
		fs.rmSync(`${lock}.queue`, { recursive: true });
		assert.equal(tryTake(lock, me), true);
	});

	it("runs a nested job at once while its group holds the lock, though the holder was killed alone", async () => {
		const lock = freshLock();
		const done = path.join(path.dirname(lock), "nested-ran");
		const nested = `import { holdAndRun } from ${JSON.stringify(SCRIPT)}; await holdAndRun(${JSON.stringify(lock)}, "touch ${done}");`;
		const job = holder(lock, `sleep 1; ${JSON.stringify(process.execPath)} --input-type=module -e '${nested}'`);
		await until(() => taken(lock) && groupOf(lock) !== undefined);
		job.kill("SIGKILL");
		await until(() => fs.existsSync(done));
	});
});

describe("heavy idle limit", { concurrency: true }, () => {
	it("stops a job that uses no CPU for the limit, samples it, frees the lock and exits with 124", async () => {
		const lock = freshLock();
		const ran = idleRun(lock, "sleep 30; :", "0.05");
		await until(() => taken(lock) && groupOf(lock) !== undefined);
		const group = groupOf(lock) as number;
		const { code, printed, tmp, outlived } = await finish(ran, group);
		assert.equal(code, 124);
		assert.match(printed, /so it was stuck and is stopped\. It counts as not run/);
		assert.equal(taken(lock), false);
		assert.equal(outlived, false);
		if (process.platform === "darwin") {
			const [folder] = fs.readdirSync(path.join(tmp, "heavy-stuck"));
			assert.ok(fs.readdirSync(path.join(tmp, "heavy-stuck", folder as string)).length > 0, "no samples were saved");
			assert.match(printed, /Samples of its processes are in /);
		}
	});

	it("stops what a stuck job runs in a group of its own with it", async () => {
		const lock = freshLock();
		const out = path.join(path.dirname(lock), "group");
		const { code, printed } = await idleRun(lock, inOwnGroup("sleep 12; :", out), "0.05");
		assert.equal(code, 124, printed);
		assert.equal(groupRuns(Number(fs.readFileSync(out, "utf8"))), false);
	});

	it("does not stop a job whose work goes on in a group of its own past the limit", async () => {
		const lock = freshLock();
		const work = "i=0; while [ $i -lt 25 ]; do sleep 0.2; i=$((i + 1)); done";
		const { code, printed } = await idleRun(lock, inOwnGroup(work, path.join(path.dirname(lock), "group")), "0.05");
		assert.equal(code, 0, printed);
	});

	it("does not stop a job that keeps a CPU busy past the limit", async () => {
		const lock = freshLock();
		const { code } = await idleRun(lock, BUSY, "0.06");
		assert.equal(code, 0);
		assert.equal(taken(lock), false);
	});

	it("stops a job that only looks again and again for what never comes", async () => {
		const lock = freshLock();
		const looks = `${JSON.stringify(process.execPath)} -e 'setInterval(() => {}, 10)'`;
		const { code, printed } = await idleRun(lock, looks, "0.1");
		assert.equal(code, 124, printed);
		assert.match(printed, /used next to no CPU for 0\.1 minutes/);
		assert.equal(taken(lock), false);
	});

	it("stops a job that keeps a CPU busy for twice the limit with no process started or ended", async () => {
		const lock = freshLock();
		const { code, printed } = await idleRun(lock, `${JSON.stringify(process.execPath)} -e 'while (true);'`, "0.05");
		assert.equal(code, 124, printed);
		assert.match(printed, /ran for 0\.1 minutes/);
		assert.equal(taken(lock), false);
	});

	it("does not stop a job that uses no CPU but keeps starting processes past the limit", async () => {
		const lock = freshLock();
		// About 5 seconds of `while :; do sleep 0.2; done`: a new sleep at every look, and no CPU.
		const { code, printed } = await idleRun(lock, "i=0; while [ $i -lt 25 ]; do sleep 0.2; i=$((i + 1)); done", "0.05");
		assert.equal(code, 0, printed);
		assert.equal(taken(lock), false);
	});

	it("never stops a job when the limit is 0", async () => {
		const lock = freshLock();
		assert.equal((await idleRun(lock, "sleep 1; :", "0")).code, 0);
	});

	it("refuses a limit that is not a number of minutes, before it takes the lock", async () => {
		const lock = freshLock();
		const { code, printed } = await idleRun(lock, ":", "soon");
		assert.equal(code, 2);
		assert.match(printed, /HEAVY_IDLE_MINUTES must be a number of minutes/);
		assert.equal(taken(lock), false);
	});

	it("ends cleanly when the job ends on its own while it is sampled", { skip: process.platform !== "darwin" && "without sample, a Mac tool, sampling takes no time" }, async () => {
		const lock = freshLock();
		// Idle past the 3-second limit, then ends while its two processes are sampled, a second each.
		const ran = idleRun(lock, "sleep 4; :", "0.05");
		await until(() => taken(lock) && groupOf(lock) !== undefined);
		const { code, printed, outlived } = await finish(ran, groupOf(lock) as number);
		assert.equal(code, 0, printed);
		assert.equal(outlived, false);
		assert.equal(taken(lock), false);
	});

	it("does not count the time a Mac slept with the job", async () => {
		const lock = freshLock();
		const ran = idleRun(lock, "sleep 11; :", "0.1");
		await until(() => taken(lock) && groupOf(lock) !== undefined);
		// It has looked at the job once. Stopping heavy.mjs alone past the 6-second limit then stands in
		// for the sleep.
		await new Promise((resolve) => setTimeout(resolve, 1300));
		const { pid } = JSON.parse(fs.readlinkSync(lock)) as { pid: number };
		process.kill(pid, "SIGSTOP");
		await new Promise((resolve) => setTimeout(resolve, 6500));
		process.kill(pid, "SIGCONT");
		const { code, printed, outlived } = await finish(ran, groupOf(lock) as number);
		assert.equal(code, 0, printed);
		assert.equal(outlived, false);
	});

	it("does not take a job for stuck while ps says nothing, and still stops it on a signal", async () => {
		const lock = freshLock();
		const tools = path.join(path.dirname(lock), "tools");
		fs.mkdirSync(tools);
		fs.writeFileSync(path.join(tools, "ps"), "#!/bin/sh\nexit 1\n", { mode: 0o755 });
		const env = { ...process.env, HEAVY_IDLE_MINUTES: "0.02", PATH: `${tools}:${process.env.PATH}` };
		const ran = runJob(lock, "sleep 30; :", env);
		await until(() => taken(lock) && groupOf(lock) !== undefined);
		const { pid, group } = JSON.parse(fs.readlinkSync(lock)) as { pid: number; group: number };
		// Past the 1.2-second limit, twice over.
		await new Promise((resolve) => setTimeout(resolve, 3500));
		assert.equal(groupRuns(group), true);
		process.kill(pid, "SIGTERM");
		const { code, printed, outlived } = await finish(ran.then((result) => ({ ...result, tmp: "" })), group);
		assert.equal(code, 143, printed);
		assert.equal(outlived, false);
		assert.equal(taken(lock), false);
	});

	it("still stops the job and frees the lock when the samples folder cannot be made", async () => {
		const lock = freshLock();
		const notAFolder = path.join(path.dirname(lock), "tmp-file");
		fs.writeFileSync(notAFolder, "");
		const ran = idleRun(lock, "sleep 12; :", "0.05", notAFolder);
		await until(() => taken(lock) && groupOf(lock) !== undefined);
		const group = groupOf(lock) as number;
		const { code, printed, outlived } = await finish(ran, group);
		assert.equal(code, 124, printed);
		assert.match(printed, /No samples could be taken/);
		assert.equal(taken(lock), false);
		assert.equal(outlived, false);
	});

	it("stops a stuck process the job left running after its shell ended, and keeps the shell's exit code", async () => {
		const lock = freshLock();
		const ran = idleRun(lock, "sleep 12 & exit 3", "0.05");
		await until(() => taken(lock) && groupOf(lock) !== undefined);
		const group = groupOf(lock) as number;
		const { code, printed, outlived } = await finish(ran, group);
		assert.equal(code, 3, printed);
		assert.match(printed, /the job ended by itself, but a process it left running .* so that process was stopped to free the lock\. The job's own exit code stands\./);
		assert.doesNotMatch(printed, /counts as not run/);
		assert.equal(taken(lock), false);
		assert.equal(outlived, false);
	});
});

/** A shell command that writes the job's niceness and cargo worker variables to `out`. */
function envProbe(out: string) {
	return `${JSON.stringify(process.execPath)} -e ${JSON.stringify(
		`import("node:os").then(async (os) => { const fs = await import("node:fs"); fs.writeFileSync(${JSON.stringify(out)}, JSON.stringify({ nice: os.getPriority(), buildJobs: process.env.CARGO_BUILD_JOBS ?? null, testThreads: process.env.RUST_TEST_THREADS ?? null })); });`,
	)}`;
}

/** Runs `command` under `holdAndRun(lock, command)` with `env` and reads the probe output written to `out`. */
async function runEnv(lock: string, command: string, out: string, env: NodeJS.ProcessEnv) {
	const { code, printed } = await runJob(lock, command, env);
	const data = fs.existsSync(out) ? JSON.parse(fs.readFileSync(out, "utf8")) : { nice: Number.NaN, buildJobs: null, testThreads: null };
	return { code, printed, ...(data as { nice: number; buildJobs: string | null; testThreads: string | null }) };
}

function cleanEnv(extra: NodeJS.ProcessEnv = {}) {
	const env: NodeJS.ProcessEnv = { ...process.env };
	delete env.CI;
	delete env.CARGO_BUILD_JOBS;
	delete env.RUST_TEST_THREADS;
	delete env.GODSPEED_HEAVY_HELD;
	return { ...env, ...extra };
}

describe("heavy local throttle", { concurrency: true }, () => {
	const maxNice = process.platform === "darwin" ? 20 : 19;

	it("runs local jobs at lower priority with default build and test thread limits", async () => {
		const lock = freshLock();
		const out = path.join(path.dirname(lock), "env.json");
		const baseNice = os.getPriority();
		const result = await runEnv(lock, envProbe(out), out, cleanEnv());
		assert.equal(result.code, 0, result.printed);
		assert.equal(result.buildJobs, "6");
		assert.equal(result.testThreads, "6");
		assert.equal(result.nice, Math.min(maxNice, baseNice + 10));
	});

	it("keeps explicit CARGO_BUILD_JOBS and RUST_TEST_THREADS values", async () => {
		const lock = freshLock();
		const out = path.join(path.dirname(lock), "env.json");
		const result = await runEnv(lock, envProbe(out), out, cleanEnv({ CARGO_BUILD_JOBS: "2", RUST_TEST_THREADS: "3" }));
		assert.equal(result.code, 0, result.printed);
		assert.equal(result.buildJobs, "2");
		assert.equal(result.testThreads, "3");
	});

	it("does not lower priority a second time for a nested job", async () => {
		const lock = freshLock();
		const out = path.join(path.dirname(lock), "env.json");
		const baseNice = os.getPriority();
		// Outer stays at baseNice (CI=1) while the nested job runs with CI unset, so a double-nice
		// regression is caught even when this test itself runs under heavy.mjs at nice 10.
		const nested = `env -u CI ${JSON.stringify(process.execPath)} --input-type=module -e ${JSON.stringify(`import { holdAndRun } from ${JSON.stringify(SCRIPT)}; await holdAndRun(${JSON.stringify(lock)}, ${JSON.stringify(envProbe(out))});`)}`;
		const result = await runEnv(lock, nested, out, cleanEnv({ CI: "1" }));
		assert.equal(result.code, 0, result.printed);
		assert.equal(result.nice, baseNice);
	});

	it("leaves priority and thread limits untouched in CI", async () => {
		const lock = freshLock();
		const out = path.join(path.dirname(lock), "env.json");
		const baseNice = os.getPriority();
		const result = await runEnv(lock, envProbe(out), out, cleanEnv({ CI: "1" }));
		assert.equal(result.code, 0, result.printed);
		assert.equal(result.buildJobs, null);
		assert.equal(result.testThreads, null);
		assert.equal(result.nice, baseNice);
	});
});
