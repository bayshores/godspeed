import assert from "node:assert/strict";
import { describe, it } from "node:test";
import { parseFault, rewrite } from "../../scripts/looks-sweep-list.mjs";

const WORDS = "words txt:home:title at x 10, y 20: 2.40 under 2.8 (words [150, 150, 150] on [120, 120, 120])";
const MARK = "mark step at x 975, y 412: 1.20 under 3 (mark [80, 80, 80] on [70, 70, 70])";
const run = (pass: string, faults: { screen: string; fault: string }[]) => ({ ran: new Set([pass]), found: faults.map((fault) => ({ pass, ...fault })) });

describe("the looks sweep's list", () => {
	it("names a fault by its part, and for a mark by its place", () => {
		assert.equal(parseFault(WORDS).what, "words txt:home:title at");
		assert.equal(parseFault(WORDS).measured, 2.4);
		assert.equal(parseFault(MARK).what, "mark step at x 975, y 412:");
		assert.equal(parseFault("key ctl:head:find pressed: words 2.73 under 2.8 (words [1, 2, 3] on [4, 5, 6])").measured, 2.73);
		assert.equal(parseFault("rule 3, cut off: txt:home:continue at x 529.0 to 656.0, y 144.0 to 186.0 in ctl:home:continue").what, "rule 3, cut off: txt:home:continue at");
	});

	it("removes a fault that is gone and keeps the passes that did not run", () => {
		const list = { "fog-start-blue home words txt:home:title at": "Finding 1, 2.40: under 2.8", "plain-mid-start-olive home words txt:home:title at": "Finding 1, 2.40: under 2.8" };
		const { list: next, changed } = rewrite(list, run("fog-start-blue", []), { add: false });
		assert.deepEqual(next, { "plain-mid-start-olive home words txt:home:title at": "Finding 1, 2.40: under 2.8" });
		assert.deepEqual(changed.removed, ["fog-start-blue home words txt:home:title at"]);
	});

	it("raises a number that measures better and never lowers one", () => {
		const list = { "fog-start-blue home words txt:home:title at": "Finding 1, 2.30: under 2.8" };
		const better = rewrite(list, run("fog-start-blue", [{ screen: "home", fault: WORDS }]), { add: false });
		assert.equal(better.list["fog-start-blue home words txt:home:title at"], "Finding 1, 2.40: under 2.8");
		const worse = rewrite({ "fog-start-blue home words txt:home:title at": "Finding 1, 2.50: under 2.8" }, run("fog-start-blue", [{ screen: "home", fault: WORDS }]), { add: false });
		assert.equal(worse.list["fog-start-blue home words txt:home:title at"], "Finding 1, 2.50: under 2.8");
	});

	it("lowers only the entries it is given that measure worse, and refuses any other", () => {
		const list = {
			"fog-start-blue home words txt:home:title at": "Finding 1, 2.50: under 2.8",
			"fog-start-blue home words txt:home:lead at": "Finding 1, 2.50: under 2.8",
		};
		const found = run("fog-start-blue", [
			{ screen: "home", fault: WORDS },
			{ screen: "home", fault: WORDS.replace("txt:home:title", "txt:home:lead") },
		]);
		const lowered = rewrite(list, found, { add: false, lower: new Set(["fog-start-blue home words txt:home:title at"]) });
		assert.equal(lowered.list["fog-start-blue home words txt:home:title at"], "Finding 1, 2.40: under 2.8");
		assert.equal(lowered.list["fog-start-blue home words txt:home:lead at"], "Finding 1, 2.50: under 2.8");
		assert.deepEqual(lowered.changed.lowered, ["fog-start-blue home words txt:home:title at"]);
		const better = rewrite({ "fog-start-blue home words txt:home:title at": "Finding 1, 2.30: under 2.8" }, found, { add: false, lower: new Set(["fog-start-blue home words txt:home:title at", "fog-start-blue home words txt:home:gone at"]) });
		assert.deepEqual(better.changed.refused, ["fog-start-blue home words txt:home:title at", "fog-start-blue home words txt:home:gone at"]);
	});

	it("adds a new fault only when asked, and never one of no finding", () => {
		const found = run("fog-start-blue", [
			{ screen: "home", fault: WORDS },
			{ screen: "deadline", fault: MARK },
			{ screen: "home", fault: "hollow box: reg:home:feed at x 0, y 0 has an empty band" },
			{ screen: "home", fault: "rule 3, cut off: txt:home:continue at x 529.0 to 656.0, y 144.0 to 186.0 in ctl:home:continue" },
		]);
		const kept = rewrite({}, found, { add: false });
		assert.deepEqual(kept.list, {});
		assert.equal(kept.changed.left.length, 4);
		const added = rewrite({}, found, { add: true });
		assert.deepEqual(added.list, {
			"fog-start-blue deadline mark step at x 975, y 412:": "Finding 4, 1.20: under 3 (mark [80, 80, 80] on [70, 70, 70])",
			"fog-start-blue home words txt:home:title at": "Finding 1, 2.40: under 2.8 (words [150, 150, 150] on [120, 120, 120])",
		});
		assert.deepEqual(added.changed.left, ["fog-start-blue home hollow box: reg:home:feed at", "fog-start-blue home rule 3, cut off: txt:home:continue at"]);
		const largest = rewrite({}, run("largest-text", [{ screen: "home", fault: "rule 3, cut off: txt:home:continue at x 529.0 to 656.0, y 144.0 to 186.0 in ctl:home:continue" }]), { add: true });
		assert.match(largest.list["largest-text home rule 3, cut off: txt:home:continue at"]!, /^Finding 3: rule 3/);
	});
});
