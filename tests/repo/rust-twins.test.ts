/**
 * Values two files each hold a copy of: the JavaScript the app runs (the Claude helper, its stand-in,
 * the release scripts) and the Rust code, or the gpui app and the teacher's prompt and tools. A change on one side only fails here. Each value is read from its source file as text.
 */
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { describe, it } from "node:test";
import { claudeHelperBinaryName } from "../../scripts/build-claude-helper.mjs";
import { LESSON_CHECKS } from "../../scripts/gpui-smoke.mjs";

const read = (path: string) => readFileSync(new URL(`../../${path}`, import.meta.url), "utf-8");

/** The quoted texts of `const NAME ... = <value>;`, in either language. */
function strings(source: string, name: string): string[] {
	const value = new RegExp(`const ${name}\\b[^=]*=([\\s\\S]*?);\\s*$`, "m").exec(source)?.[1];
	assert.ok(value !== undefined, `no const ${name} found`);
	const found = [...value.matchAll(/"((?:[^"\\]|\\.)*)"/g)].map((m) => m[1]!);
	assert.ok(found.length > 0, `const ${name} holds no text`);
	return found;
}

describe("the Claude helper's tool server", () => {
	it("is the name godspeed's tools are told apart by", () => {
		const helper = read("crates/runtime/src/claude/claude-helper.mjs");
		const protocol = read("crates/runtime/src/claude/protocol.rs");
		assert.deepEqual(strings(helper, "TOOL_SERVER"), strings(protocol, "TOOL_SERVER"));
	});
});

describe("the agent isolation environment variable", () => {
	it("is shared between the Rust runtime and the Claude helper", () => {
		const helper = read("crates/runtime/src/claude/claude-helper.mjs");
		const session = read("crates/runtime/src/session.rs");
		assert.deepEqual(strings(helper, "ISOLATE_ENV"), strings(session, "ISOLATE_ENV"));
	});
});

describe("the teacher's question for a date", () => {
	it("is asked by a tool the Ask page has, which says what the Skip key sends", () => {
		const talk = read("crates/app/src/derive/talk.rs");
		const tools = JSON.parse(read("crates/services/src/talk/tools.json")) as { name: string; description: string }[];
		const [dateTool, lessonTool, skip] = ["DATE_TOOL", "LESSON_TOOL", "SKIP_LINE"].map((name) => strings(talk, name)[0]!);
		const said = `"${skip}"`;
		assert.ok(tools.some((tool) => tool.name === lessonTool), lessonTool);
		assert.ok(tools.find((tool) => tool.name === dateTool)?.description.includes(said), "tools.json");
		assert.ok(read("crates/services/src/talk/prompt.rs").includes(said), "prompt.rs");
	});
});

describe("the self-test's stand-in teacher", () => {
	it("tells a Study quick chat by words the chat's prompt and helper test both hold", () => {
		const [key] = strings(read("scripts/layout-helper.mjs"), "TALK_KEY");
		assert.ok(read("crates/services/src/talk/prompt.rs").includes(key!), `the prompt no longer says "${key}"`);
		assert.ok(read("tests/desktop/layout-helper.test.ts").includes(key!), `layout-helper.test.ts no longer says "${key}"`);
	});
});

describe("the packaged gpui app's smoke test", () => {
	it("names the self-test's lesson checks as the app does", () => {
		const selfTest = read("crates/app/src/self_test/mod.rs");
		assert.deepEqual(LESSON_CHECKS, [...strings(selfTest, "LESSON"), ...strings(selfTest, "LESSON_UI")]);
	});
});

describe("the packaged Claude helper binary", () => {
	it("shares its executable names between Rust runtime/startup and the packaging scripts", () => {
		const session = read("crates/runtime/src/session.rs");
		const start = read("crates/app/src/start.rs");
		const expected = [claudeHelperBinaryName("windows"), claudeHelperBinaryName("linux")];
		assert.deepEqual(strings(session, "HELPER_BINARY"), expected);
		for (const name of expected) {
			assert.ok(start.includes(`agent/${name}`), `start.rs should check agent/${name}`);
		}
	});
});
