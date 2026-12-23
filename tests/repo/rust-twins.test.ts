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

describe("the self-test's stand-in teacher", () => {
	it("tells a chat session by words the chat prompt and helper test both hold", () => {
		const [key] = strings(read("scripts/layout-helper.mjs"), "TALK_KEY");
		assert.ok(read("crates/agent/prompts/chat/20-workspace.md").includes(key!), `the prompt no longer says "${key}"`);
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

describe("the app's id on Windows", () => {
	it("is the one the installer registers", () => {
		assert.deepEqual(strings(read("crates/app/src/os/notify.rs"), "APP_ID"), strings(read("scripts/gpui-package-common.mjs"), "BUNDLE_ID"));
	});
});

describe("the looks sweep's list script", () => {
	it("names the text-size passes as the sweep does", () => {
		const sweep = read("crates/app/src/layout_check/looks_sweep.rs");
		assert.deepEqual(strings(read("scripts/looks-sweep-list.mjs"), "TEXT_SIZE_PASSES"), [...strings(sweep, "SMALLEST"), ...strings(sweep, "LARGEST")]);
	});
});

describe("the look a plugin's page gets", () => {
	it("holds every variable the plugin docs name, and no other", () => {
		const look = read("docs/plugins/host-tools.md").split("## The look")[1] ?? "";
		const promised: string[] = [];
		for (const [, cell] of look.matchAll(/^\| (`--[^|]*)\|/gm)) {
			for (const [, name] of cell!.matchAll(/`(-[^`]+)`/g)) {
				// `-sm` in the table stands for the name before it with that ending.
				promised.push(name!.startsWith("--") ? name! : promised.at(-1)!.replace(/-[^-]+$/, name!));
			}
		}
		assert.ok(promised.includes("--border-radius-lg"), `the reader of the table is broken: ${promised}`);
		const sent = [...read("crates/app/src/browser/plugin_look.rs").matchAll(/\("(--[a-z-]+)",/g)].map((m) => m[1]!);
		assert.deepEqual(sent.sort(), promised.sort());
	});
});

describe("the newest chat format the godspeed skill reads", () => {
	it("is the one the app saves", () => {
		const skill = /^NEWEST_CHAT_VERSION = (\d+)$/m.exec(read("integrations/skills/godspeed/scripts/_data.py"))?.[1];
		const app = /const CURRENT_CHAT_VERSION: i64 = (\d+);/.exec(read("crates/core/src/contracts/chat.rs"))?.[1];
		assert.ok(app !== undefined, "no CURRENT_CHAT_VERSION found");
		assert.equal(skill, app);
	});
});
