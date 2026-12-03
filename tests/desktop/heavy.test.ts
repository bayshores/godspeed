import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import * as fs from "node:fs";
import * as os from "node:os";
import * as path from "node:path";
import { describe, it } from "node:test";
import { commandOf, joinLine, release, tryTake } from "../../scripts/heavy.mjs";

/** A process id that has ended. */
function endedPid() {
	const run = spawnSync("/bin/sh", ["-c", "echo $$"], { encoding: "utf8" });
	return Number(run.stdout.trim());
}

function freshLock() {
	return path.join(fs.mkdtempSync(path.join(os.tmpdir(), "heavy-")), "lock");
}

const owner = (pid: number, since: number) => ({ pid, folder: "/somewhere", command: "cargo test", since });

describe("heavy lock", () => {
	it("takes a free lock, records its owner, and frees it on release", () => {
		const lock = freshLock();
		const me = owner(process.pid, 1);
		joinLine(lock, me);
		assert.equal(tryTake(lock, me), true);
		assert.equal(JSON.parse(fs.readFileSync(path.join(lock, "owner.json"), "utf8")).pid, process.pid);
		release(lock, me);
		assert.equal(fs.existsSync(lock), false);
	});

	it("waits for a holder whose process runs, and says who it is", () => {
		const lock = freshLock();
		fs.mkdirSync(lock);
		fs.writeFileSync(path.join(lock, "owner.json"), JSON.stringify(owner(process.ppid, Date.now())));
		const me = owner(process.pid, 1);
		joinLine(lock, me);
		assert.match(String(tryTake(lock, me)), /"cargo test" in \/somewhere/);
	});

	it("clears a lock whose holder's process has ended", () => {
		const lock = freshLock();
		fs.mkdirSync(lock);
		fs.writeFileSync(path.join(lock, "owner.json"), JSON.stringify(owner(endedPid(), 1)));
		const me = owner(process.pid, 2);
		joinLine(lock, me);
		assert.equal(tryTake(lock, me), true);
	});

	it("never clears a lock taken by hand, which has no owner file", () => {
		const lock = freshLock();
		fs.mkdirSync(lock);
		const me = owner(process.pid, 1);
		joinLine(lock, me);
		assert.match(String(tryTake(lock, me)), /taken by hand/);
		assert.equal(fs.existsSync(lock), true);
	});

	it("lets the job that started waiting first go first, skipping ended ones", () => {
		const lock = freshLock();
		const earlier = owner(process.ppid, 1);
		const ended = owner(endedPid(), 0);
		const me = owner(process.pid, 2);
		joinLine(lock, ended);
		joinLine(lock, earlier);
		joinLine(lock, me);
		assert.match(String(tryTake(lock, me)), /earlier job in line/);
		assert.equal(tryTake(lock, earlier), true);
		release(lock, earlier);
		assert.equal(tryTake(lock, me), true);
	});

	it("adds the arguments after the command quoted, so npm run layout -- <flags> reaches the script", () => {
		assert.equal(commandOf(["node scripts/layout.mjs", "--only", "it's"]), "node scripts/layout.mjs '--only' 'it'\\''s'");
	});
});
