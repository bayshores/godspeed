import assert from "node:assert/strict";
import { describe, it } from "node:test";
import {
	allDirPaths,
	canDropInto,
	findDirNode,
	findFileNode,
	flattenVisibleTree,
	formatFileSize,
	fullPathFor,
	joinTreePath,
	mentionTextFor,
	parentOfPath,
	pathBreadcrumbs,
	type TreeNode,
} from "../../src/shared/core/index.ts";

const SAMPLE: TreeNode[] = [
	{
		kind: "dir",
		name: "Weeks",
		relPath: "Weeks",
		children: [
			{
				kind: "dir",
				name: "Week 1",
				relPath: "Weeks/Week 1",
				children: [
					{
						kind: "file",
						name: "notes.md",
						relPath: "Weeks/Week 1/notes.md",
						size: 2048,
						supported: true,
						fileId: "f_1",
						spaceKind: "study",
						status: "ready",
					},
				],
			},
		],
	},
	{
		kind: "file",
		name: "syllabus.pdf",
		relPath: "syllabus.pdf",
		size: 120_000,
		supported: true,
		fileId: "f_2",
		spaceKind: "info",
		status: "ready",
	},
];

describe("file-tree helpers", () => {
	it("flattens expanded directories and auto-expands matching branches on filter", () => {
		const collapsed = flattenVisibleTree(SAMPLE, new Set(), "");
		assert.deepEqual(
			collapsed.map((r) => r.node.relPath),
			["Weeks", "syllabus.pdf"],
		);

		const expanded = flattenVisibleTree(SAMPLE, new Set(["Weeks", "Weeks/Week 1"]), "");
		assert.deepEqual(
			expanded.map((r) => [r.node.relPath, r.depth]),
			[
				["Weeks", 0],
				["Weeks/Week 1", 1],
				["Weeks/Week 1/notes.md", 2],
				["syllabus.pdf", 0],
			],
		);

		const filtered = flattenVisibleTree(SAMPLE, new Set(), "notes");
		assert.deepEqual(
			filtered.map((r) => r.node.relPath),
			["Weeks", "Weeks/Week 1", "Weeks/Week 1/notes.md"],
		);
	});

	it("validates drag-and-drop targets safely", () => {
		assert.equal(canDropInto("syllabus.pdf", "Weeks"), true);
		assert.equal(canDropInto("Weeks/Week 1/notes.md", ""), true);
		// Same parent is a no-op
		assert.equal(canDropInto("syllabus.pdf", ""), false);
		assert.equal(canDropInto("Weeks/Week 1/notes.md", "Weeks/Week 1"), false);
		// Dropping a folder into itself or a descendant is refused
		assert.equal(canDropInto("Weeks", "Weeks"), false);
		assert.equal(canDropInto("Weeks", "Weeks/Week 1"), false);
	});

	it("joins paths, resolves parents, full paths, breadcrumbs, sizes, mentions and lookups", () => {
		assert.equal(joinTreePath("", "Week 1"), "Week 1");
		assert.equal(joinTreePath("Weeks/", "/Week 1"), "Weeks/Week 1");
		assert.equal(parentOfPath("Weeks/Week 1/notes.md"), "Weeks/Week 1");
		assert.equal(parentOfPath("syllabus.pdf"), "");
		assert.equal(fullPathFor("/Users/me/Course/", "Weeks/notes.md"), "/Users/me/Course/Weeks/notes.md");
		assert.equal(fullPathFor("C:\\School\\CS", "Weeks/notes.md"), "C:\\School\\CS\\Weeks\\notes.md");
		assert.deepEqual(pathBreadcrumbs("Weeks/Week 1/notes.md"), [
			{ label: "Weeks", relPath: "Weeks" },
			{ label: "Week 1", relPath: "Weeks/Week 1" },
			{ label: "notes.md", relPath: "Weeks/Week 1/notes.md" },
		]);
		assert.equal(formatFileSize(512), "512 B");
		assert.equal(formatFileSize(2048), "2.0 KB");
		assert.equal(formatFileSize(3 * 1024 * 1024), "3.0 MB");
		assert.equal(mentionTextFor("Weeks/notes.md"), "`Weeks/notes.md`");
		assert.deepEqual(allDirPaths(SAMPLE), ["Weeks", "Weeks/Week 1"]);
		assert.equal(findDirNode(SAMPLE, "Weeks/Week 1")?.name, "Week 1");
		assert.equal(findFileNode(SAMPLE, "Weeks/Week 1/notes.md")?.name, "notes.md");
	});
});
