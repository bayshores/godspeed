import assert from "node:assert/strict";
import { describe, it } from "node:test";
import type { TalkChat } from "../../src/shared/core/contracts/talk-chats.ts";
import { askedRows, chatState, keepReplied } from "../../src/frontend/components/teacher/asked-model.ts";

/** A chat whose newest reply ended whole, unless `answered` says it was stopped or failed. */
const chat = (id: string, running = false, answered = true): TalkChat => ({ id, title: `Title ${id}`, updatedAt: "2026-11-27T10:00:00Z", agent: null, model: null, running, answered });
const a = chat("a");
const b = chat("b");
const c = chat("c");

describe("the rows of You asked", () => {
	it("a chat the teacher works in is working", () => {
		assert.deepEqual(askedRows([chat("a", true)], [], [], null), [{ id: "a", title: "Title a", state: "working" }]);
	});

	it("the chat whose card waits needs you, running or not", () => {
		assert.deepEqual(askedRows([a, chat("b", true)], ["a"], [], null)[0], { id: "a", title: "Title a", state: "needs you" });
		assert.equal(askedRows([chat("a", true)], ["a"], [], null)[0]?.state, "needs you", "waiting beats working");
	});

	it("a chat answered while its page was shut is replied", () => {
		assert.deepEqual(askedRows([a], [], ["a"], null), [{ id: "a", title: "Title a", state: "replied" }]);
	});

	it("a chat at rest that nobody waits on has no row", () => {
		assert.deepEqual(askedRows([a, b], [], [], null), []);
	});

	it("leaves out the chat on screen, whose own thread says it all", () => {
		assert.deepEqual(askedRows([chat("a", true), chat("b", true)], ["a"], [], "a").map((r) => r.id), ["b"]);
		assert.deepEqual(askedRows([a], [], ["a"], "a"), []);
	});

	it("keeps the order of the chats", () => {
		const rows = askedRows([chat("c", true), a, chat("b", true)], [], ["a"], null);
		assert.deepEqual(rows.map((r) => [r.id, r.state]), [["c", "working"], ["a", "replied"], ["b", "working"]]);
	});

	it("a replied id with no chat left has no row", () => {
		assert.deepEqual(askedRows([a], [], ["gone"], null), []);
	});
});

describe("what a chat's teacher does now", () => {
	it("waits for the learner, works, or neither", () => {
		assert.equal(chatState(chat("a", true), ["a"]), "needs you", "waiting beats working");
		assert.equal(chatState(a, ["a"]), "needs you");
		assert.equal(chatState(chat("a", true), []), "working");
		assert.equal(chatState(chat("a", true), ["b"]), "working");
		assert.equal(chatState(a, []), null);
	});

	it("says needs you for every chat that waits, not only the first", () => {
		assert.deepEqual(askedRows([chat("a", true), chat("b", true)], ["a", "b"], [], null).map((r) => r.state), ["needs you", "needs you"]);
	});
});

describe("the chats answered while their page was shut", () => {
	it("a chat that ran at the last read and rests now joins", () => {
		assert.deepEqual(keepReplied([], [chat("a", true)], [a], null), ["a"]);
	});

	it("one that never ran, or was at rest both times, does not", () => {
		assert.deepEqual(keepReplied([], [a], [a], null), []);
		assert.deepEqual(keepReplied([], [], [a], null), [], "a chat that is new at rest");
	});

	it("one whose reply was stopped or failed does not join", () => {
		assert.deepEqual(keepReplied([], [chat("a", true), chat("b", true)], [chat("a", false, false), b], null), ["b"]);
	});

	it("one already there stays while it rests", () => {
		assert.deepEqual(keepReplied(["a"], [a], [a, b], null), ["a"]);
	});

	it("leaves when it runs again, when it is on screen, or when it is gone", () => {
		assert.deepEqual(keepReplied(["a"], [a], [chat("a", true)], null), [], "runs again");
		assert.deepEqual(keepReplied(["a"], [a], [a], "a"), [], "shown");
		assert.deepEqual(keepReplied(["a"], [chat("a", true)], [a], "a"), [], "shown, even if it just ran");
		assert.deepEqual(keepReplied(["a"], [a], [b], null), [], "gone");
	});

	it("keeps the order of the chats read", () => {
		assert.deepEqual(keepReplied(["c"], [chat("a", true)], [a, b, c], null), ["a", "c"]);
	});
});
