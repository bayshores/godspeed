/**
 * Follow's slip: where it shows (with Follow on or off), and its one line while the teacher works,
 * writes its reply, waits for the learner, and is done.
 */
import assert from "node:assert/strict";
import { describe, it } from "node:test";
import type { AgentAction } from "../../src/shared/core/events.ts";
import { DONE_MS, slipPlace, slipView } from "../../src/frontend/components/teacher/follow-slip-model.ts";
import type { TimelineRow } from "../../src/frontend/components/teacher/timeline-model.ts";

const t0 = Date.parse("2026-11-22T20:00:00Z");
const iso = (ms: number) => new Date(t0 + ms).toISOString();
const step = (id: string, ms: number, text: string): TimelineRow => ({ kind: "step", id, at: iso(ms), text, link: null });
const hw7: AgentAction = { id: "a1", at: iso(2000), agent: "Claude Code", label: "Adding HW7", spaceId: "spc", target: { kind: "deadline", id: "d7" }, page: "/space/deadline/d7" };
const rows: TimelineRow[] = [step("s1", 0, "Looking at CSE 21"), step("s2", 1000, "Reading HW7_F26.pdf, page 1"), { kind: "change", id: "a1", at: iso(2000), text: "Adding HW7", action: hw7 }];
const base = { path: "/space/deadlines", panelShut: true, live: true, writing: false, rows, endedAt: null, pause: null, offer: null, open: false, now: t0 + 2000 };

describe("where the slip shows", () => {
	it("on any page but a lesson, a mock, a cheat sheet or the Ask page", () => {
		for (const path of ["/", "/space", "/space/files", "/space/deadlines", "/space/deadline/d7", "/graph", "/settings", "/new"]) assert.equal(slipPlace(path), true, path);
		for (const path of ["/chat/c1", "/space/mock/spc/m1", "/space/deadline/d7/cheat-sheet", "/ask", "/ask/chat_1"]) assert.equal(slipPlace(path), false, path);
	});
	it("shows regardless of Follow (passing through an offer or held open), and never on focused pages or while the panel is open", () => {
		const offered = slipView({ ...base, offer: hw7 });
		assert.notEqual(offered, null);
		assert.equal(offered?.waiting?.id, "a1", "an offer or held open passes through to the slip's Go to key");
		assert.equal(slipView({ ...base, path: "/chat/c1" }), null);
		assert.equal(slipView({ ...base, path: "/ask" }), null);
		assert.equal(slipView({ ...base, path: "/ask/chat_1" }), null);
		assert.equal(slipView({ ...base, panelShut: false }), null, "the open panel's Activity lists the steps");
		assert.notEqual(slipView(base), null);
	});
});

describe("the slip's line", () => {
	it("holds the newest step steadily without flickering to Thinking, then says Writing reply when the server starts streaming text", () => {
		const active = slipView({ ...base, now: t0 + 20_000 })!;
		assert.deepEqual([active.line, active.mark, active.count, active.changesAt], ["Adding HW7", "live", "3 steps", null]);
		assert.deepEqual(active.past.map((r) => r.id), ["s1", "s2"], "the list leaves out what the line says");
		const writing = slipView({ ...base, writing: true, now: t0 + 20_000 })!;
		assert.deepEqual([writing.line, writing.mark, writing.count, writing.changesAt], ["Writing reply", "live", "3 steps", null]);
		assert.equal(writing.past.length, 3, "every step is past while writing the reply");
	});
	it("a round with nothing yet says Thinking with no count", () => {
		const none = slipView({ ...base, rows: [] })!;
		assert.deepEqual([none.line, none.count], ["Thinking", null]);
	});
	it("says why Follow waits, with the change it waits to show", () => {
		const typing = slipView({ ...base, pause: { why: "type", waiting: hw7 } })!;
		assert.deepEqual([typing.line, typing.mark, typing.count, typing.waiting?.id, typing.paused], ["Paused while you type", "still", "3 steps", "a1", true]);
		assert.equal(slipView({ ...base, pause: { why: "dialog", waiting: null } })!.line, "Paused while this is open");
	});
	it("an ended round says Done with its count for 8 s, longer while its list is open", () => {
		assert.equal(DONE_MS, 8000);
		const ended = { ...base, live: false, endedAt: t0 + 5000 };
		const done = slipView({ ...ended, now: t0 + 5000 })!;
		assert.deepEqual([done.line, done.mark, done.count, done.changesAt], ["Done, 3 steps", "done", null, t0 + 5000 + DONE_MS]);
		assert.equal(slipView({ ...ended, now: t0 + 5000 + DONE_MS }), null);
		assert.equal(slipView({ ...ended, now: t0 + 5000 + DONE_MS, open: true })?.line, "Done, 3 steps");
		assert.equal(slipView({ ...ended, rows: [], now: t0 + 5000 }), null, "a round with no rows has no Done");
		assert.equal(slipView({ ...ended, rows: rows.slice(0, 1), now: t0 + 5000 })?.line, "Done, 1 step");
	});
});
