import assert from "node:assert/strict";
import { describe, it } from "node:test";
import type { RhythmGap, SpaceGap } from "../../src/shared/core/contracts/space.ts";
import { byDueMoment, gapDeadline, gapDueMs, outlinesIn } from "../../src/frontend/components/gap-model.ts";

const outline = (spaceId: string, day: string): RhythmGap => ({ spaceId, key: `${spaceId}:${day}`, title: "Homework this week?", line: "It came every week.", answer: "None this week", close: false, kind: "homework", day, name: "HW7", label: "HW7?" });
const nothing: SpaceGap = { spaceId: "spc_21", key: "spc_21:ddl_t2:recent", title: "Nothing coming up", line: "Test 2 was the last.", answer: "Nothing new", close: false };
const deadline = (date: string, time?: string) => ({ kind: "deadline" as const, deadline: { date, ...(time ? { time } : {}) } });
const gap = (day: string, spaceId = "spc_21") => ({ kind: "gap" as const, gap: outline(spaceId, day) });

describe("outlinesIn", () => {
	it("keeps the rhythm gaps of the given spaces, in order", () => {
		const a = outline("spc_21", "2026-11-23");
		const b = outline("spc_29", "2026-11-24");
		assert.deepEqual(outlinesIn([a, b], ["spc_21", "spc_29"]), [a, b]);
	});

	it("drops a gap with no rhythm and a gap of another space", () => {
		const a = outline("spc_21", "2026-11-23");
		assert.deepEqual(outlinesIn([nothing, a, outline("spc_29", "2026-11-23")], ["spc_21"]), [a]);
	});

	it("keeps none when there are no spaces", () => {
		assert.deepEqual(outlinesIn([outline("spc_21", "2026-11-23")], []), []);
	});
});

describe("an outline's due moment", () => {
	it("is a deadline with no time on its day", () => {
		assert.deepEqual(gapDeadline(outline("spc_21", "2026-11-23")), { date: "2026-11-23" });
	});

	it("is the end of its day, 23:59 local", () => {
		assert.equal(gapDueMs(outline("spc_21", "2026-11-23")), new Date(2026, 10, 23, 23, 59).getTime());
	});
});

describe("byDueMoment", () => {
	it("puts the soonest first, outlines among deadlines", () => {
		const rows = [deadline("2026-11-25"), gap("2026-11-23"), deadline("2026-11-24", "09:00")];
		assert.deepEqual(byDueMoment(rows), [rows[1], rows[2], rows[0]]);
	});

	it("puts an outline after a deadline due earlier that day and before one with no time", () => {
		const early = deadline("2026-11-23", "09:00");
		const noTime = deadline("2026-11-23");
		const mine = gap("2026-11-23");
		assert.deepEqual(byDueMoment([noTime, early, mine]), [early, mine, noTime]);
	});

	it("puts an outline before a deadline due at the same moment, wherever it was listed", () => {
		const mine = gap("2026-11-23");
		const noTime = deadline("2026-11-23");
		assert.deepEqual(byDueMoment([noTime, mine]), [mine, noTime]);
		assert.deepEqual(byDueMoment([mine, noTime]), [mine, noTime]);
	});

	it("keeps the order of deadlines due at the same moment", () => {
		const a = { ...deadline("2026-11-23"), id: "a" };
		const b = { ...deadline("2026-11-23"), id: "b" };
		assert.deepEqual(byDueMoment([a, b]), [a, b]);
	});

	it("leaves the list it was given as it was", () => {
		const rows = [deadline("2026-11-25"), gap("2026-11-23")];
		const before = [...rows];
		byDueMoment(rows);
		assert.deepEqual(rows, before);
	});
});
