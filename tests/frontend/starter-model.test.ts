import assert from "node:assert/strict";
import { describe, it } from "node:test";
import { everything, startersFor, type IdeaFacts } from "../../src/frontend/components/teacher/starter-model.ts";

const CSE = { id: "s1", name: "CSE 21", files: 3 };
const deadline = (id: string, name: string, kind: IdeaFacts["deadlines"][number]["kind"], date: string, spaceId = "s1") => ({ id, name, kind, date, spaceId });
const HW = deadline("hw 6", "HW 6", "homework", "2026-11-20");
const MIDTERM = deadline("mt", "Midterm 2", "exam", "2026-11-25");
const facts = (over: Partial<IdeaFacts> = {}): IdeaFacts => ({ space: CSE, spaces: 1, gaps: [], deadlines: [MIDTERM, HW], notesFolder: false, ...over });
const starters = (over: Partial<IdeaFacts> = {}) => startersFor(facts(over));

describe("the lines to try", () => {
	it("an open space's lines name the space, and Find only shows when it has files", () => {
		assert.deepEqual(starters(), ["What should I study in CSE 21?", "What do I know in CSE 21?", "Find something in my files", "Teach me a new topic"]);
		assert.deepEqual(starters({ space: { ...CSE, files: 0 } }), ["What should I study in CSE 21?", "What do I know in CSE 21?", "Teach me a new topic"], "no files to look in");
	});

	it("with spaces but none open the plain ones, and with no space yet the ones that start one", () => {
		assert.deepEqual(starters({ space: null }), ["What should I study?", "Teach me a new topic", "Add a deadline"]);
		assert.deepEqual(starters({ space: null, spaces: 0, deadlines: [] }), ["Set up a space from my files", "Teach me a new topic", "Build me a path to a goal"]);
	});

	it("an update line comes first when a space looks out of date: that space's, or one for all of them", () => {
		assert.deepEqual(starters({ gaps: [{ id: "s1", name: "CSE 21" }] }), ["Update CSE 21", "What should I study in CSE 21?", "What do I know in CSE 21?", "Find something in my files"], "the last one drops out");
		assert.deepEqual(starters({ space: null, gaps: [{ id: "s2", name: "CSE 29" }] }), ["Update CSE 29", "What should I study?", "Teach me a new topic", "Add a deadline"], "another space's gap, none open");
		const two = [{ id: "s1", name: "CSE 21" }, { id: "s2", name: "CSE 29" }];
		assert.equal(starters({ gaps: two })[0], "Update my spaces");
		assert.equal(starters({ space: null, gaps: two })[0], "Update my spaces");
	});

	it("never more than four", () => {
		for (const f of [facts(), facts({ space: null }), facts({ spaces: 0, space: null }), facts({ gaps: [{ id: "s1", name: "CSE 21" }] })]) assert.ok(startersFor(f).length <= 4);
	});
});

describe("everything the teacher can be asked", () => {
	const lines = (f: IdeaFacts) => everything(f).flatMap((g) => g.ideas);
	const idea = (f: IdeaFacts, start: string) => lines(f).find((i) => i.line.startsWith(start));

	it("is grouped, and carries the learner's own names", () => {
		assert.deepEqual(everything(facts()).map((g) => g.name), ["Learn", "Deadlines", "Spaces and files", "About you"]);
		assert.deepEqual(idea(facts(), "Get me ready"), { line: "Get me ready for HW 6", needs: null }, "the soonest deadline");
		assert.deepEqual(idea(facts(), "Help me with"), { line: "Help me with HW 6", needs: null });
		assert.deepEqual(idea(facts(), "Make a cheat sheet"), { line: "Make a cheat sheet for HW 6", needs: null });
		assert.deepEqual(idea(facts(), "Write a mock exam"), { line: "Write a mock exam for Midterm 2", needs: null });
		assert.deepEqual(idea(facts(), "What do I know"), { line: "What do I know in CSE 21?", needs: null });
	});

	it("a job that cannot work yet says what it needs", () => {
		const bare = facts({ space: null, spaces: 0, deadlines: [] });
		assert.deepEqual(idea(bare, "Get me ready"), { line: "Get me ready for a deadline", needs: "needs a deadline" });
		assert.deepEqual(idea(bare, "Help me with"), { line: "Help me with my homework", needs: "needs a homework deadline" });
		assert.deepEqual(idea(bare, "Make a cheat sheet"), { line: "Make a cheat sheet", needs: "needs a deadline" });
		assert.deepEqual(idea(bare, "Write a mock exam"), { line: "Write a mock exam", needs: "needs an exam or quiz deadline" });
		assert.deepEqual(idea(bare, "Add a deadline"), { line: "Add a deadline", needs: "needs a space" });
		assert.deepEqual(idea(bare, "Find something"), { line: "Find something in my files", needs: "needs files in a space" });
		assert.deepEqual(idea(bare, "What do I know"), { line: "What do I know?", needs: "needs a space" });
		assert.equal(idea(bare, "Teach me")?.needs, null);
		assert.equal(idea(facts(), "Draw it")?.needs, "needs an open lesson");
	});

	it("Note this waits for a notes folder", () => {
		assert.deepEqual(idea(facts(), "Note this"), { line: "Note this", needs: "needs Obsidian or a notes folder" });
		assert.deepEqual(idea(facts({ notesFolder: true }), "Note this"), { line: "Note this", needs: null });
	});

	it("a deadline's kind decides its jobs: no mock for homework, no cheat sheet for an interview", () => {
		assert.equal(idea(facts({ deadlines: [HW] }), "Write a mock exam")?.needs, "needs an exam or quiz deadline");
		const interview = facts({ deadlines: [deadline("iv", "Onsite", "interview", "2026-11-21")] });
		assert.equal(idea(interview, "Make a cheat sheet")?.needs, "needs a deadline");
		assert.equal(idea(interview, "Write a mock exam")?.line, "Write a mock exam for Onsite");
	});

	it("names the active space's deadlines, and every space's with none active", () => {
		const other = deadline("o", "Essay", "project", "2026-11-19", "s2");
		assert.equal(idea(facts({ deadlines: [other, HW] }), "Get me ready")?.line, "Get me ready for HW 6");
		assert.equal(idea(facts({ space: null, deadlines: [other, HW] }), "Get me ready")?.line, "Get me ready for Essay");
	});

	it("Spaces and files always holds the update line: the open space's, or all spaces' with none open", () => {
		const group = (f: IdeaFacts) => everything(f).find((g) => g.name === "Spaces and files")!.ideas.map((i) => i.line);
		assert.deepEqual(group(facts()), ["Update CSE 21", "Set up a space from my files", "Find something in my files"]);
		assert.deepEqual(group(facts({ space: null }))[0], "Update my spaces");
		assert.deepEqual(group(facts({ space: null, spaces: 0, deadlines: [] })), ["Set up a space from my files", "Find something in my files"], "no space to update");
	});

	it("no line twice", () => {
		for (const f of [facts(), facts({ space: null, spaces: 0, deadlines: [] })]) {
			const all = lines(f).map((i) => i.line);
			assert.equal(new Set(all).size, all.length);
		}
	});
});

