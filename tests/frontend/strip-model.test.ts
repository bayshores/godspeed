/**
 * The strip's model (strip-model.ts): what the strip marks at rest, the
 * rows its peek lists, what a click does, the lessons whose reply waits
 * and the deadline in its last day.
 */
import assert from "node:assert/strict";
import { describe, it } from "node:test";
import { dueSoon, keepReady, noticeCount, stripClick, stripView } from "../../src/frontend/components/strip/strip-model.ts";

const nothing = { talkWaits: null, working: false, work: null, ready: [], asking: [] };
const reading = { doing: "Reading files", count: "6 of 17" };
const counting = { id: "l1", title: "Counting" };

describe("the strip at rest", () => {
	it("marks nothing while nothing is live: a still square", () => {
		assert.deepEqual(stripView(nothing), { square: "still", waitsAt: null, flag: null, rows: [] });
	});

	it("its square breathes while the teacher works", () => {
		assert.equal(stripView({ ...nothing, working: true }).square, "working");
		assert.equal(stripView({ ...nothing, working: true, talkWaits: "chat_a" }).square, "still", "it waits for the learner");
	});

	it("puts what waits for the learner on the highlighter: a card in an Ask chat first, then a reply in another lesson", () => {
		const card = stripView({ ...nothing, talkWaits: "chat_a" });
		assert.deepEqual([card.flag, card.waitsAt], ["needs you", "/ask/chat_a"], "a card in an Ask chat");
		assert.deepEqual([stripView({ ...nothing, ready: [counting] }).flag, stripView({ ...nothing, ready: [counting] }).waitsAt], ["your turn", null]);
		assert.equal(stripView({ ...nothing, ready: [counting], talkWaits: "chat_a" }).flag, "needs you");
		assert.equal(stripView({ ...nothing, work: reading, working: true }).flag, null, "work under way waits for nobody");
	});

	it("says needs you while a lesson's teacher waits for the learner to allow something", () => {
		const asks = stripView({ ...nothing, working: true, asking: ["l1", "l2"], ready: [counting] });
		assert.deepEqual([asks.flag, asks.waitsAt, asks.square], ["needs you", "/chat/l1", "still"], "the oldest, and the teacher waits");
	});

	it("an Ask chat comes before a lesson, and an id that needs encoding is encoded", () => {
		assert.equal(stripView({ ...nothing, talkWaits: "chat_a", asking: ["l1"] }).waitsAt, "/ask/chat_a");
		assert.equal(stripView({ ...nothing, talkWaits: "a b/c" }).waitsAt, "/ask/a%20b%2Fc");
		assert.equal(stripView({ ...nothing, asking: ["a b"] }).waitsAt, "/chat/a%20b");
	});
});

describe("the peek's rows", () => {
	it("first what waits for the learner, then what works", () => {
		const second = { id: "l2", title: "Limits" };
		assert.deepEqual(stripView({ ...nothing, work: reading, ready: [counting, second] }).rows, [
			{ kind: "ready", lesson: counting },
			{ kind: "ready", lesson: second },
			{ kind: "work", work: reading },
		]);
	});

	it("the teacher's own need is the status row's, never a row of its own", () => {
		assert.deepEqual(stripView({ ...nothing, talkWaits: "chat_a" }).rows, []);
	});

	it("counts the folded notices in words", () => {
		assert.equal(noticeCount(1), "1 notice");
		assert.equal(noticeCount(2), "2 notices");
	});
});

describe("a click on the strip", () => {
	it("opens the teacher's panel, or closes it", () => {
		assert.equal(stripClick(null, false), "open");
		assert.equal(stripClick(null, true), "close");
	});
	it("goes to the page of the chat that waits for the learner to allow something, panel open or not", () => {
		assert.deepEqual(stripClick("/ask/chat_a", false), { go: "/ask/chat_a" });
		assert.deepEqual(stripClick("/chat/l1", true), { go: "/chat/l1" });
	});
});

describe("the lessons whose reply waits", () => {
	const chats = [
		{ id: "l1", title: "Counting" },
		{ id: "l2", title: "Proofs" },
	];

	it("a settled lesson joins last, once", () => {
		assert.deepEqual(keepReady([], chats, "l2"), [{ id: "l2", title: "Proofs" }]);
		assert.deepEqual(keepReady([chats[1]!, chats[0]!], chats, "l2"), [chats[0], chats[1]]);
	});

	it("a chat that is not a lesson adds nothing", () => {
		assert.deepEqual(keepReady([chats[0]!], chats, "talk"), [chats[0]]);
	});

	it("a deleted lesson drops out and a renamed one takes its new title", () => {
		assert.deepEqual(keepReady([{ id: "gone", title: "Old" }, { id: "l1", title: "Count" }], chats, null), [chats[0]]);
	});
});

describe("the deadline in its last day", () => {
	const now = new Date(2026, 10, 14, 12, 0).getTime();
	const at = (id: string, date: string, time?: string) => ({ id, spaceId: "c21", name: id, date, ...(time ? { time } : {}) });

	const soon = [at("week", "2026-11-20", "10:00"), at("tonight", "2026-11-14", "23:59"), at("sooner", "2026-11-14", "18:00")];

	it("the soonest one due within 24 hours", () => {
		assert.equal(dueSoon(soon, now, "/space")?.id, "sooner");
	});

	it("none when the next is a day away or already past", () => {
		assert.equal(dueSoon([at("past", "2026-11-14", "09:00"), at("later", "2026-11-15", "12:30")], now, "/space"), null);
		assert.equal(dueSoon([], now, "/space"), null);
	});

	it("none on Home, which lists them, and not the one whose own page is open", () => {
		assert.equal(dueSoon(soon, now, "/"), null);
		assert.equal(dueSoon(soon, now, "/space/deadline/sooner")?.id, "tonight");
		assert.equal(dueSoon(soon, now, "/space/deadline/sooner/cheat-sheet")?.id, "tonight");
		assert.equal(dueSoon(soon, now, "/space/deadlines")?.id, "sooner");
	});
});
