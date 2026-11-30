import assert from "node:assert/strict";
import { describe, it } from "node:test";
import { readProposals } from "../../src/shared/core/index.ts";
import { formatApproxTokens, summarizeSelectedFiles, waitingUpdatesLabel, weightTitle, weightTone } from "../../src/frontend/components/proposals/proposals-model.ts";

describe("proposals contract & model", () => {
	it("parses files and space-check proposals safely", () => {
		const parsed = readProposals({
			proposals: [
				{
					id: "files:spc_1",
					kind: "files",
					spaceId: "spc_1",
					title: "2 new files in CSE 21",
					weight: { tier: "medium", label: "2 files, 18 pages, ~9k tokens" },
					files: [
						{ id: "f1", name: "Week 1.pdf", estimatedTokens: 6000, sizeLabel: "12 pages · ~6k" },
						{ id: "f2", name: "Notes.md", estimatedTokens: 3000, sizeLabel: "~3k" },
					],
				},
				{
					id: "check:spc_1",
					kind: "space-check",
					spaceId: "spc_1",
					title: "Check CSE 21",
					reasons: ["Midterm has no linked study files yet"],
					weight: { tier: "light", label: "1 item, ~4.5k tokens" },
					askPrompt: "Update CSE 21",
				},
				{ id: "bad", kind: "files", files: [] },
			],
		});
		assert.equal(parsed.length, 2);
		assert.equal(parsed[0]!.kind, "files");
		assert.equal(parsed[1]!.kind, "space-check");
	});

	it("recalculates button labels cleanly as files are checked and unchecked", () => {
		const files = [
			{ id: "f1", name: "A.pdf", estimatedTokens: 6000, sizeLabel: "10 pages · ~6k" },
			{ id: "f2", name: "B.pdf", estimatedTokens: 12000, sizeLabel: "20 pages · ~12k" },
		];
		assert.equal(summarizeSelectedFiles(files, new Set()).primaryLabel, "Read into graph (~18k)");
		assert.equal(summarizeSelectedFiles(files, new Set(["f2"])).primaryLabel, "Read 1, keep 1 searchable (~6k)");
		assert.equal(summarizeSelectedFiles(files, new Set(["f1", "f2"])).primaryLabel, "Keep searchable (0 tokens)");
	});

	it("formats token estimates, weights, and waiting counts", () => {
		assert.equal(formatApproxTokens(850), "<1k");
		assert.equal(formatApproxTokens(3500), "~3.5k");
		assert.equal(weightTitle("heavy"), "Heavy");
		assert.equal(weightTone("heavy"), "hints");
		assert.equal(waitingUpdatesLabel(1), "1 update waiting");
		assert.equal(waitingUpdatesLabel(3), "3 updates waiting");
	});
});
