import assert from "node:assert/strict";
import * as fs from "node:fs";
import * as os from "node:os";
import * as path from "node:path";
import { test } from "node:test";
import { analyzeDataDir, formatHealthReport, resolveDataDir } from "../../scripts/agent-health.mjs";

function makeTempDir(label: string): string {
	return fs.mkdtempSync(path.join(os.tmpdir(), `gs-agent-health-${label}-`));
}

test("resolveDataDir honors LH_DATA_DIR and falls back to the OS app data directory", () => {
	assert.equal(resolveDataDir({ LH_DATA_DIR: "/custom/data" }, "darwin", "/Users/a"), "/custom/data");
	assert.equal(resolveDataDir({}, "darwin", "/Users/a"), path.join("/Users/a", "Library", "Application Support", "godspeed", "data"));
	assert.equal(resolveDataDir({}, "linux", "/home/a"), path.join("/home/a", ".config", "godspeed", "data"));
	assert.equal(resolveDataDir({ XDG_CONFIG_HOME: "/xdg" }, "linux", "/home/a"), path.join("/xdg", "godspeed", "data"));
	assert.equal(resolveDataDir({ XDG_CONFIG_HOME: "relative" }, "linux", "/home/a"), path.join("/home/a", ".config", "godspeed", "data"));
	assert.equal(resolveDataDir({ APPDATA: "C:\\Users\\a\\AppData\\Roaming" }, "win32", "C:\\Users\\a"), path.join("C:\\Users\\a\\AppData\\Roaming", "godspeed", "data"));
});

test("analyzeDataDir handles an empty or missing data folder without writing anything", () => {
	const missing = path.join(os.tmpdir(), `gs-agent-health-missing-${Date.now()}`);
	const report = analyzeDataDir(missing);
	assert.equal(report.chatCount, 0);
	assert.equal(report.corruptChats.length, 0);
	assert.equal(report.cache.cacheWriteTokens, null);
	assert.equal(fs.existsSync(missing), false, "read-only scan must not create missing folders");
	const text = formatHealthReport(report);
	assert.match(text, /No saved chats or jobs were found/);
});

test("analyzeDataDir skips corrupt JSON and treats cacheWrite 0 on older records as unknown", () => {
	const dir = makeTempDir("legacy");
	try {
		fs.mkdirSync(path.join(dir, "chats"), { recursive: true });
		fs.writeFileSync(path.join(dir, "chats", "broken.json"), "{truncated json");
		fs.writeFileSync(
			path.join(dir, "chats", "chat_old.json"),
			JSON.stringify({
				id: "chat_old",
				messages: [
					{ id: "u1", role: "user", content: "Help me find HW7" },
					{
						id: "a1",
						role: "assistant",
						content: [{ type: "toolCall", id: "c1", name: "find", arguments: { pattern: "*HW7*" } }],
					},
					{
						id: "r1",
						role: "toolResult",
						toolCallId: "c1",
						toolName: "find",
						content: [{ type: "text", text: "Search timed out after 10s with no matches yet." }],
						isError: false,
					},
					{
						id: "a2",
						role: "assistant",
						content: [{ type: "text", text: "I could not find HW7 yet." }],
					},
				],
				turns: [
					{
						id: "t1",
						steps: [{ inputTokens: 25_000, outputTokens: 120, cacheReadTokens: 10_000, cacheWriteTokens: 0 }],
					},
				],
			}),
		);
		const report = analyzeDataDir(dir);
		assert.equal(report.chatCount, 1);
		assert.deepEqual(report.corruptChats, ["broken.json"]);
		assert.equal(report.tools.find?.calls, 1);
		assert.equal(report.tools.find?.timeouts, 1);
		assert.equal(report.tools.find?.errors, 0);
		assert.equal(report.turns.total, 1);
		assert.equal(report.turns.withToolsBeforeWords, 1);
		assert.equal(report.turns.totalCallsBeforeWords, 1);
		assert.equal(report.cache.cacheWriteTokens, null, "older records with cacheWrite 0 must remain unknown");
		assert.equal(report.cache.unknownCacheWriteSteps, 1);

		const text = formatHealthReport(report);
		assert.match(text, /1 unreadable file skipped/);
		assert.match(text, /find: 0 errors, 1 timeout \(1 total call\)/);
		assert.match(text, /Cache writes: unknown \(1 call recorded/);
		assert.doesNotMatch(text, /Cache writes: 0\b/);
	} finally {
		fs.rmSync(dir, { recursive: true, force: true });
	}
});

test("analyzeDataDir summarizes tool errors, pre-word calls, per-chat cache writes, and job delivery lag", () => {
	const dir = makeTempDir("modern");
	try {
		fs.mkdirSync(path.join(dir, "chats"), { recursive: true });
		fs.mkdirSync(path.join(dir, "jobs"), { recursive: true });
		// A legacy chat whose steps all have cacheWriteTokens: 0 stays in the unknown bucket.
		fs.writeFileSync(
			path.join(dir, "chats", "chat_legacy.json"),
			JSON.stringify({
				id: "chat_legacy",
				messages: [],
				turns: [{ id: "t_old", steps: [{ inputTokens: 1_000, outputTokens: 20, cacheReadTokens: 5_000, cacheWriteTokens: 0 }] }],
			}),
		);
		// A post-upgrade chat with both write steps and a genuine 0-write cache-hit step.
		fs.writeFileSync(
			path.join(dir, "chats", "chat_new.json"),
			JSON.stringify({
				id: "chat_new",
				messages: [
					{ id: "u1", role: "user", content: "Check syllabus" },
					{
						id: "a1",
						role: "assistant",
						content: [
							{ type: "toolCall", id: "c1", name: "read_space", arguments: { files: true } },
							{ type: "toolCall", id: "c2", name: "read_passage", arguments: { file_id: "f_1" } },
						],
					},
					{
						id: "r1",
						role: "toolResult",
						toolCallId: "c1",
						toolName: "read_space",
						content: [{ type: "text", text: "Tool \"read_space\" timed out after 30s — the result was discarded" }],
						isError: true,
					},
					{
						id: "r2",
						role: "toolResult",
						toolCallId: "c2",
						toolName: "read_passage",
						content: [{ type: "text", text: "Networking lecture: TCP connection timed out while waiting for ACK." }],
						isError: false,
					},
					{
						id: "a2",
						role: "assistant",
						content: [
							{ type: "text", text: "The midterm is Tuesday." },
							{ type: "toolCall", id: "q1", name: "quiz", arguments: { question: "Ready?" } },
						],
					},
					{
						id: "ans1",
						role: "toolResult",
						toolCallId: "q1",
						toolName: "quiz",
						content: [{ type: "text", text: "{\"pick\":\"yes\"}" }],
						details: { kind: "quiz", correct: true },
						isError: false,
					},
					{
						id: "a3",
						role: "assistant",
						content: [{ type: "text", text: "Great, let us start with problem 1." }],
					},
				],
				turns: [
					{
						id: "t1",
						steps: [
							{ inputTokens: 10, outputTokens: 80, cacheReadTokens: 0, cacheWriteTokens: 24_000 },
							{ inputTokens: 4, outputTokens: 150, cacheReadTokens: 24_000, cacheWriteTokens: 6_000 },
						],
					},
					{
						id: "t2",
						steps: [{ inputTokens: 12_000, outputTokens: 50, cacheReadTokens: 8_000, cacheWriteTokens: 0 }],
					},
				],
			}),
		);
		fs.writeFileSync(
			path.join(dir, "jobs", "job_1.json"),
			JSON.stringify({
				id: "job_1",
				status: "done",
				finishedAt: "2026-12-07T00:00:00.000Z",
				deliveredAt: "2026-12-07T00:00:05.000Z",
			}),
		);
		fs.writeFileSync(path.join(dir, "jobs", "job_bad.json"), "{bad");

		const report = analyzeDataDir(dir);
		assert.equal(report.tools.read_space?.errors, 1);
		assert.equal(report.tools.read_space?.timeouts, 1);
		assert.equal(report.tools.read_passage?.timeouts, 0, "document text mentioning 'timed out' on a non-error result is not a tool timeout");
		assert.equal(report.tools.quiz, undefined, "learner quiz answers are not counted as tool calls");
		assert.equal(report.turns.total, 2);
		assert.equal(report.turns.withToolsBeforeWords, 1);
		assert.equal(report.turns.totalCallsBeforeWords, 2);
		assert.equal(report.turns.maxCallsBeforeWords, 2);
		assert.equal(report.cache.cacheWriteTokens, 30_000);
		assert.equal(report.cache.recordedCacheWriteSteps, 3, "0-write cache-hit step in a write-tracked chat counts honestly");
		assert.equal(report.cache.cacheReadOnWriteTrackedSteps, 32_000);
		assert.equal(report.cache.unknownCacheWriteSteps, 1, "all-zero legacy chat stays in the unknown bucket");
		assert.equal(report.cache.cacheReadTokens, 37_000);
		assert.equal(report.jobCount, 1);
		assert.deepEqual(report.corruptJobs, ["job_bad.json"]);
		assert.deepEqual(report.deliveryLagSeconds, [5]);

		const text = formatHealthReport(report);
		assert.match(text, /read_space: 1 error, 1 timeout \(1 total call\)/);
		assert.match(text, /1 of 2 turns \(50%\) called a tool before writing any words/);
		assert.match(text, /Cache writes: 30,000 tokens across 3 calls in write-tracked chats/);
		assert.match(text, /Write-to-read ratio in write-tracked chats: 0\.94x \(30,000 written vs 32,000 read\)/);
		assert.match(text, /Unknown cache writes: 1 call from older chats/);
		assert.match(text, /Job delivery lag: median 5\.0s, max 5\.0s across 1 timestamped job/);
	} finally {
		fs.rmSync(dir, { recursive: true, force: true });
	}
});

test("analyzeDataDir handles a non-directory chats or jobs path without throwing", () => {
	const dir = makeTempDir("non-dir");
	try {
		fs.writeFileSync(path.join(dir, "chats"), "not a folder");
		fs.writeFileSync(path.join(dir, "jobs"), "not a folder");
		const report = analyzeDataDir(dir);
		assert.equal(report.chatCount, 0);
		assert.equal(report.jobCount, 0);
	} finally {
		fs.rmSync(dir, { recursive: true, force: true });
	}
});
