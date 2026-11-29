import assert from "node:assert/strict";
import { describe, it } from "node:test";
import { panelCloses, type PanelSeen } from "../../src/frontend/components/teacher/panel-auto-model.ts";

const calm: PanelSeen = { replying: false, ownBox: false };

describe("the panel closes by itself", () => {
	it("when a lesson reply starts", () => {
		assert.equal(panelCloses({ ...calm, ownBox: true }, { replying: true, ownBox: true }), true);
	});

	it("when a page with its own box for the teacher opens", () => {
		assert.equal(panelCloses(calm, { replying: null, ownBox: true }), true);
	});

	it("not for a reply already running, or a page already open, when it looks", () => {
		assert.equal(panelCloses({ replying: true, ownBox: true }, { replying: true, ownBox: true }), false);
		assert.equal(panelCloses({ replying: null, ownBox: true }, { replying: null, ownBox: true }), false);
		assert.equal(panelCloses({ replying: null, ownBox: false }, { replying: true, ownBox: false }), false, "no lesson was open before, so no reply started");
	});

	it("not on a page without its own box, or when a reply ends", () => {
		assert.equal(panelCloses(calm, calm), false);
		assert.equal(panelCloses({ replying: true, ownBox: true }, { replying: false, ownBox: true }), false);
		assert.equal(panelCloses({ replying: false, ownBox: true }, { replying: null, ownBox: false }), false);
	});
});
