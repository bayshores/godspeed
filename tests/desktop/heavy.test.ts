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

/** Whether a process of the group still runs. */
function groupRuns(group: number) {
	try {
		process.kill(-group, 0);
		return true;
	} catch {
		return false;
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

describe("heavy lock", () => {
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
