/**
 * docs/features.md lists every feature with the control that reaches it. This fails a row that is
 * not six cells or not made by the learner or the teacher, a teacher tool that is in no row, and a
 * name in a row's Covers that is no tool where only a tool belongs: every name of a row the teacher
 * makes, and a name with an underscore, which no key action or route has. That the control is in
 * the gpui app is not checked yet.
 */
import assert from "node:assert/strict";
import { describe, it } from "node:test";
import { rows, tools } from "./features-table.ts";

describe("docs/features.md", () => {
	it("has six cells in every row and a made by that is learner or teacher", () => {
		const bad = rows().filter((row) => row.cells !== 6 || (row.madeBy !== "learner" && row.madeBy !== "teacher"));
		assert.deepEqual(
			bad.map((row) => row.feature),
			[],
			"These rows need exactly six cells (a | inside a cell splits it) and Made by learner or teacher.",
		);
	});

	it("covers every teacher tool", () => {
		const covered = new Set(rows().flatMap((row) => row.covers));
		const missing = tools.filter((name) => !covered.has(name));
		assert.deepEqual(missing, [], "Put each in the Covers cell of the row of the feature it is the home of, in backticks (a tool only the teacher itself uses goes in the row \"The agent's own tools\").");
	});

	it("names in Covers no tool that is gone", () => {
		const gone = rows().flatMap((row) =>
			row.covers.filter((token) => (row.madeBy === "teacher" || token.includes("_")) && !tools.includes(token)).map((token) => `${token} (row "${row.feature}")`),
		);
		assert.deepEqual(gone, [], "These are no teacher tool. Fix the typo, or remove the name if the tool is gone.");
	});
});
