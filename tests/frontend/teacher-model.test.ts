/**
 * The teacher's pure parts: visit pacing and the >5
 * burst, and Follow (stop / pause / resume).
 */
import assert from "node:assert/strict";
import { describe, it } from "node:test";
import type { AgentAction } from "../../src/shared/core/events.ts";
import { BURST_LIMIT, STEP_MS, nextStep, pastLabel, targetKey } from "../../src/frontend/components/teacher/tour.ts";
import {
	FOLLOW_DEFAULT,
	GO_OFFER_MS,
	RESUME_MS,
	followHeld,
	moveWaits,
	followMoves,
	followPause,
	followReducer,
	followVisits,
	goOffer,
	heldStill,
	openWaits,
	pageName,
	parseFollow,
	safePage,
	samePlace,
	sheetDeadline,
	type FollowState,
} from "../../src/frontend/components/teacher/follow.ts";
function action(over: Partial<AgentAction> = {}): AgentAction {
	return { id: "act_1", at: "2026-10-28T16:00:00.000Z", agent: "Claude Code", label: "Adding HW 5", spaceId: "cls_a", target: { kind: "deadline", id: "ddl_1" }, page: "/", ...over };
}

describe("visits", () => {
	it("visits one change at a time, about 0.6 s apart", () => {
		assert.equal(STEP_MS, 600);
		const q = [action({ id: "a" }), action({ id: "b" })];
		const step = nextStep(q);
		assert.equal(step.step, "visit");
		if (step.step === "visit") {
			assert.equal(step.action.id, "a");
			assert.deepEqual(step.rest.map((a) => a.id), ["b"]);
		}
		assert.deepEqual(nextStep([]), { step: "done" });
	});
	it("up to 5 waiting still tours; more light up together on the best page", () => {
		const five = Array.from({ length: BURST_LIMIT }, (_, i) => action({ id: `a${i}` }));
		assert.equal(nextStep(five).step, "visit");
		const eight = Array.from({ length: 8 }, (_, i) => action({ id: `a${i}`, label: `Adding HW ${i}`, page: `/space/deadline/d${i}` }));
		const step = nextStep(eight);
		assert.equal(step.step, "burst");
		if (step.step === "burst") {
			assert.equal(step.actions.length, 8);
			assert.equal(step.page, "/space/deadlines", "multiple deadlines burst onto Deadlines");
			assert.equal(step.spaceId, "cls_a");
		}
	});
	it("groups 2+ consecutive same-space deadline edits onto /space/deadlines instead of flipping pages", () => {
		const q = [
			action({ id: "d1", page: "/space/deadline/d1", target: { kind: "deadline", id: "d1" } }),
			action({ id: "d2", page: "/space/deadline/d2", target: { kind: "deadline", id: "d2" } }),
			action({ id: "f1", page: "/space/files", target: { kind: "file", id: "f1" } }),
		];
		const step = nextStep(q);
		assert.equal(step.step, "burst");
		if (step.step === "burst") {
			assert.deepEqual(step.actions.map((a) => a.id), ["d1", "d2"]);
			assert.equal(step.page, "/space/deadlines");
			assert.equal(step.spaceId, "cls_a");
			assert.deepEqual(step.rest.map((a) => a.id), ["f1"]);
		}
	});
	it("labels read as done for Recent; targets key their elements", () => {
		assert.equal(pastLabel("  Reading 06_Counting.pdf"), "Read 06_Counting.pdf");
		assert.equal(pastLabel("Adding Lab 4"), "Added Lab 4");
		assert.equal(pastLabel("Marking HW 5 done"), "Marked HW 5 done");
		assert.equal(pastLabel("Something else"), "Something else");
		assert.equal(pastLabel("Closing CSE 21"), "Closed CSE 21");
		assert.equal(pastLabel("Reopening CSE 21"), "Reopened CSE 21");
		assert.equal(targetKey({ kind: "file", id: "f_1" }), "file:f_1");
	});
});

describe("follow", () => {
	const on: FollowState = FOLLOW_DEFAULT;
	it("is on by default and remembers only an explicit off", () => {
		assert.equal(FOLLOW_DEFAULT.on, true);
		assert.equal(parseFollow(null), true);
		assert.equal(parseFollow("1"), true);
		assert.equal(parseFollow("0"), false);
	});
	it("only the switch turns it off and on", () => {
		const off = followReducer(on, { type: "toggle", on: false });
		assert.equal(off.on, false);
		assert.equal(followReducer(off, { type: "toggle", on: true }).on, true);
	});
	it("waits while you type or a dialog is open, says which, and catches up 3 s after", () => {
		const t = 1_000_000;
		assert.equal(followPause(followReducer(on, { type: "toggle", on: false }), true, t), null, "off never waits");
		assert.equal(followPause(on, false, t), null);
		assert.equal(followPause(on, true, t), "dialog");
		const typed = followReducer(on, { type: "busy", at: t, why: "type" });
		assert.equal(followPause(typed, false, t + RESUME_MS - 1), "type");
		assert.equal(followPause(typed, false, t + RESUME_MS), null);
		const closed = followReducer(typed, { type: "busy", at: t + 1000, why: "dialog" });
		assert.equal(followPause(closed, false, t + 1000 + RESUME_MS - 1), "dialog", "a dialog just closed still holds it, as a dialog");
	});
	it("holds the window on a mock, and on a lesson only with unsent text", () => {
		assert.equal(followHeld("/space/mock/m1", false), true);
		assert.equal(followHeld("/chat/c1", false), false);
		assert.equal(followHeld("/chat/c1", true), true);
		assert.equal(followHeld("/", true), false);
	});
	it("switches space first on a space page, never for Home", () => {
		assert.deepEqual(followMoves({ page: "/space/files", spaceId: "cls_b" }, { path: "/", activeSpace: "cls_a", lessonDraft: false, asked: false }), { switchSpace: { to: "cls_b" }, go: "/space/files" });
		assert.deepEqual(followMoves({ page: "/", spaceId: "cls_b" }, { path: "/", activeSpace: "cls_a", lessonDraft: false, asked: false }), { switchSpace: null, go: null });
		assert.deepEqual(followMoves({ page: "/space", spaceId: "cls_a" }, { path: "/graph", activeSpace: "cls_a", lessonDraft: false, asked: false }), { switchSpace: null, go: "/space" });
		assert.deepEqual(followMoves({ page: "/graph", spaceId: null }, { path: "/graph", activeSpace: "cls_a", lessonDraft: false, asked: false }), { switchSpace: { to: null }, go: null });
		// A lesson opens in its own space, so the sidebar lists it.
		assert.deepEqual(followMoves({ page: "/chat/c2", spaceId: "cls_b" }, { path: "/", activeSpace: null, lessonDraft: false, asked: false }), { switchSpace: { to: "cls_b" }, go: "/chat/c2" });
		// Unsent text in the lesson on screen keeps the window there.
		assert.deepEqual(followMoves({ page: "/space", spaceId: "cls_b" }, { path: "/chat/c1", activeSpace: "cls_a", lessonDraft: true, asked: false }), { switchSpace: null, go: null });
		assert.deepEqual(followMoves({ page: "/space", spaceId: "cls_a" }, { path: "/chat/c1", activeSpace: "cls_a", lessonDraft: false, asked: false }), { switchSpace: null, go: "/space" });
		assert.deepEqual(followMoves({ page: "/space", spaceId: "cls_a" }, { path: "/chat/c1", activeSpace: "cls_a", lessonDraft: true, asked: true }), { switchSpace: null, go: "/space" }, "the learner asked to go");
		// A mock keeps the window too.
		assert.deepEqual(followMoves({ page: "/chat/c2", spaceId: "cls_a" }, { path: "/space/mock/cls_a/mock_1", activeSpace: "cls_a", lessonDraft: false, asked: false }), { switchSpace: null, go: null });
		assert.deepEqual(followMoves({ page: "/chat/c2", spaceId: "cls_a" }, { path: "/space/mock/cls_a/mock_1", activeSpace: "cls_a", lessonDraft: false, asked: true }), { switchSpace: null, go: "/chat/c2" });
	});
	it("only goes to the app's own pages", () => {
		for (const p of ["/", "/space", "/space/files", "/space/deadlines", "/space/deadline/ddl_0a1b2c", "/space/deadline/ddl_0a1b2c/cheat-sheet", "/graph", "/chat/c_12-ab"]) assert.equal(safePage(p), p);
		for (const p of ["javascript:alert(1)", "https://x.example", "//x.example", "/chat/../x", "/settings", "/space/deadline/../x", "/space/deadline/", "/space/deadline/ddl_1/cheat-sheet/x", "/space/mock/a/b", "/space/lessons"]) assert.equal(safePage(p), null);
	});
	it("compares both page and space for space-scoped routes", () => {
		assert.equal(samePlace({ page: "/space/files", spaceId: "cls_a" }, { path: "/space/files", activeSpace: "cls_a" }), true);
		assert.equal(samePlace({ page: "/space/files", spaceId: "cls_b" }, { path: "/space/files", activeSpace: "cls_a" }), false);
		assert.equal(samePlace({ page: "/", spaceId: "cls_b" }, { path: "/", activeSpace: "cls_a" }), true, "Home is not space-scoped");
	});
	it("with Follow off, offers 'Go to' for a fresh agent change on another page or space", () => {
		const t = Date.parse("2026-10-29T08:00:00Z");
		const change = { agent: "Claude Code", page: "/space/files", spaceId: "cls_b", at: new Date(t).toISOString() };
		assert.equal(goOffer([change], { follow: false, path: "/", activeSpace: "cls_a", now: t + 1000 }), change);
		assert.equal(goOffer([change], { follow: false, path: "/space/files", activeSpace: "cls_a", now: t + 1000 }), change, "different space on same route");
		assert.equal(goOffer([change], { follow: false, path: "/space/files", activeSpace: "cls_b", now: t + 1000 }), null, "already in that space and page");
		assert.equal(goOffer([change], { follow: true, path: "/", activeSpace: "cls_a", now: t + 1000 }), null, "Follow on goes there itself");
		assert.equal(goOffer([change], { follow: false, path: "/", activeSpace: "cls_a", now: t + GO_OFFER_MS }), null, "too old");
		assert.equal(goOffer([{ agent: "Claude Code", page: "/settings", spaceId: null, at: change.at }], { follow: false, path: "/", activeSpace: null, now: t }), null);
		assert.equal(goOffer([], { follow: false, path: "/", activeSpace: null, now: t }), null);
	});
	it("never offers the learner's own actions, app entries, or background checks", () => {
		const t = Date.parse("2026-10-29T08:00:00Z");
		const change = { agent: "Claude Code", page: "/chat/c1", spaceId: "cls_a", at: new Date(t).toISOString() };
		const own = { agent: "you", page: "/", spaceId: "cls_a", at: new Date(t + 700).toISOString() };
		const app = { agent: "godspeed", page: "/space/files", spaceId: "cls_a", at: new Date(t + 600).toISOString() };
		const checked = { agent: "Claude Code", page: "/space/deadline/ddl_1", spaceId: "cls_a", at: new Date(t + 500).toISOString(), background: true as const };
		assert.equal(goOffer([own, app, checked], { follow: false, path: "/space/deadlines", activeSpace: "cls_a", now: t + 1000 }), null);
		assert.equal(goOffer([own, app, checked, change], { follow: false, path: "/", activeSpace: "cls_a", now: t + 1000 }), change, "skips non-agent and background entries");
	});
	it("goes to the teacher's own changes, not to a check's or a study lesson's own deadline", () => {
		assert.equal(followVisits(action()), true);
		assert.equal(followVisits(action({ stay: true })), false, "the lesson stays on screen");
		assert.equal(followVisits(action({ background: true })), false);
		assert.equal(followVisits(action({ agent: "you" })), false);
		assert.equal(followVisits(action({ agent: "godspeed" })), false);
	});
	it("names the page on the button", () => {
		assert.equal(pageName("/chat/c1"), "lesson");
		assert.equal(pageName("/"), "Home");
		assert.equal(pageName("/space"), "Progress");
		assert.equal(pageName("/space/files"), "Files");
		assert.equal(pageName("/space/deadline/ddl_1"), "deadline");
		assert.equal(pageName("/space/deadline/ddl_1/cheat-sheet"), "cheat sheet");
		assert.equal(pageName("/space/deadlines"), "Deadlines");
	});
	it("knows a cheat sheet's deadline, which a lesson on it opens beside itself", () => {
		assert.equal(sheetDeadline("/space/deadline/ddl_1/cheat-sheet"), "ddl_1");
		assert.equal(sheetDeadline("/space/deadline/ddl_1"), null);
	});
});

describe("a page the agent opens", () => {
	const here = { path: "/space/files", lessonDraft: false, dialog: false };
	it("goes there whatever Follow says: nothing about Follow holds it", () => {
		assert.equal(openWaits(here), false);
		assert.equal(openWaits({ ...here, path: "/chat/c1" }), false, "a lesson with nothing unsent");
	});
	it("waits while the learner has unsent lesson text, a mock or a dialog", () => {
		assert.equal(openWaits({ ...here, path: "/chat/c1", lessonDraft: true }), true);
		assert.equal(openWaits({ ...here, path: "/space/mock/cls_a/mock_1" }), true);
		assert.equal(openWaits({ ...here, dialog: true }), true);
	});
	it("a move to a change's page waits on focused workspaces (lessons, mocks, cheat sheets, Ask), while explicit opens still go from lessons without drafts, cheat sheets, and Ask", () => {
		assert.equal(moveWaits(here, false), false);
		assert.equal(moveWaits({ ...here, dialog: true }, true), true, "a dialog holds an opened page too");
		for (const path of ["/ask", "/ask/chat_1", "/chat/c1", "/space/deadline/ddl_1/cheat-sheet"]) {
			assert.equal(moveWaits({ ...here, path }, false), true, `${path}: automatic edits hold`);
			assert.equal(moveWaits({ ...here, path }, true), false, `${path}: a page the agent explicitly opened is gone to`);
		}
		assert.equal(moveWaits({ ...here, path: "/chat/c1", lessonDraft: true }, true), true, "unsent lesson draft holds explicit opens too");
		assert.equal(moveWaits({ ...here, path: "/space/mock/cls_a/mock_1" }, true), true, "mock holds explicit opens too");
	});
	it("a held one stays offered until its page and space are reached or it is ten minutes old", () => {
		const t = Date.parse("2026-11-16T10:00:00Z");
		const held = { page: "/space/files", spaceId: "cls_b", at: new Date(t).toISOString() };
		assert.equal(heldStill(held, { path: "/chat/c1", activeSpace: "cls_a", now: t + 1000 }), true);
		assert.equal(heldStill(held, { path: "/space/files", activeSpace: "cls_a", now: t + 1000 }), true, "same route, different space");
		assert.equal(heldStill(held, { path: "/space/files", activeSpace: "cls_b", now: t + 1000 }), false, "reached");
		assert.equal(heldStill(held, { path: "/chat/c1", activeSpace: "cls_a", now: t + GO_OFFER_MS }), false, "stale");
	});
});
