/**
 * The stand-in teacher (scripts/layout-helper.mjs) that a debug build plays lessons on through
 * LH_CLAUDE_HELPER, as the gpui app's self-test does, and the server's words it must know.
 */
import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import * as fs from "node:fs";
import * as os from "node:os";
import * as path from "node:path";
import { createInterface } from "node:readline";
import { describe, it } from "node:test";
import { PLAN_ORDER_SENT_BACK, SEED_CALL, TALK_HOLDS, TALK_ROUND, WAITING_TOPIC, WRITTEN_TOPIC } from "../../scripts/layout-lessons.mjs";
import { SPRING_EXAM } from "../../scripts/layout-jobs.mjs";

describe("the stand-in agent", () => {
	it("knows the server's words for a card it sends back for plan order", () => {
		const server = fs.readFileSync(new URL("../../crates/agent/src/tools/questions.rs", import.meta.url), "utf-8");
		assert.ok(server.includes(PLAN_ORDER_SENT_BACK));
	});
});

describe("the stand-in helper", () => {
	it("plays a lesson's reply through the lesson tools and ends the turn on the question", async () => {
		const dir = fs.mkdtempSync(path.join(os.tmpdir(), "layout-helper-"));
		const helper = spawn(process.execPath, [path.join(import.meta.dirname, "../../scripts/layout-helper.mjs")], { env: { ...process.env, LAYOUT_HELPER_DIR: dir }, stdio: ["pipe", "pipe", "inherit"] });
		const lines = createInterface({ input: helper.stdout })[Symbol.asyncIterator]();
		const say = (message: object) => helper.stdin.write(`${JSON.stringify(message)}\n`);
		const next = async () => JSON.parse((await lines.next()).value as string) as { type: string; message?: { type: string; subtype?: string }; name?: string; id?: string };
		try {
			say({ type: "open", session: "s1" });
			assert.equal((await next()).type, "opened");
			say({ type: "send", session: "s1", content: [{ type: "text", text: WRITTEN_TOPIC }] });
			let message = await next();
			while (message.type === "sdk") message = await next();
			assert.equal(message.type, "tool_call");
			assert.equal(message.name, "ask_user_question");
			say({ type: "tool_result", id: message.id, content: [{ type: "text", text: "Shown." }], isError: false, endTurn: true });
			message = await next();
			assert.deepEqual([message.type, message.message?.type, message.message?.subtype], ["sdk", "result", "success"]);
		} finally {
			helper.kill();
			fs.rmSync(dir, { recursive: true, force: true });
		}
	});
	it("asks to run a command once, and writes a reply's first sentence and then reads a file, when a screen asks a held lesson", async () => {
		const dir = fs.mkdtempSync(path.join(os.tmpdir(), "layout-helper-"));
		const helper = spawn(process.execPath, [path.join(import.meta.dirname, "../../scripts/layout-helper.mjs")], { env: { ...process.env, LAYOUT_HELPER_DIR: dir }, stdio: ["pipe", "pipe", "inherit"] });
		const lines = createInterface({ input: helper.stdout })[Symbol.asyncIterator]();
		const say = (message: object) => helper.stdin.write(`${JSON.stringify(message)}\n`);
		const next = async () => JSON.parse((await lines.next()).value as string) as { type: string; tool?: string; input?: { command: string }; message?: { type: string; event?: { delta: { text: string } }; message?: { content: { type: string; text?: string; name?: string }[] } } };
		const ask = async (request: string) => {
			fs.writeFileSync(path.join(dir, "desk"), request);
			while (fs.existsSync(path.join(dir, "desk"))) await new Promise((done) => setTimeout(done, 20));
		};
		try {
			say({ type: "open", session: "s1" });
			await next();
			say({ type: "send", session: "s1", content: [{ type: "text", text: WAITING_TOPIC }] });
			assert.equal((await next()).message?.type, "system");
			await ask("approve");
			await ask("approve");
			await ask("stream");
			const seen = [];
			for (let message = await next(); message.type !== "sdk" || message.message?.type !== "stream_event"; message = await next()) seen.push(message);
			const approvals = seen.filter((message) => message.type === "approval");
			assert.equal(approvals.length, 1);
			assert.deepEqual([approvals[0]!.tool, approvals[0]!.input], ["Bash", { command: "ls notes" }]);
			// The words stream, then come whole, then a file is read: a step after them.
			let message = await next();
			while (message.message?.type === "stream_event") message = await next();
			assert.deepEqual(message.message?.message?.content.map((block) => block.type), ["text"]);
			assert.match(message.message?.message?.content[0]?.text ?? "", /^To solve an equation/);
			assert.equal((await next()).message?.message?.content[0]?.name, "Read");
		} finally {
			helper.kill();
			fs.rmSync(dir, { recursive: true, force: true });
		}
	});
	it("answers a job with its tokens and the tool it must call, and holds the spring exam's mock until it is stopped", async () => {
		const dir = fs.mkdtempSync(path.join(os.tmpdir(), "layout-helper-"));
		fs.writeFileSync(path.join(dir, "passage"), "f_000000000000:1");
		const helper = spawn(process.execPath, [path.join(import.meta.dirname, "../../scripts/layout-helper.mjs")], { env: { ...process.env, LAYOUT_HELPER_DIR: dir }, stdio: ["pipe", "pipe", "inherit"] });
		const lines = createInterface({ input: helper.stdout })[Symbol.asyncIterator]();
		const say = (message: object) => helper.stdin.write(`${JSON.stringify(message)}\n`);
		const next = async () => JSON.parse((await lines.next()).value as string) as { type: string; message?: { type: string; subtype?: string; event?: { type: string } }; name?: string; id?: string };
		const past = async (type: string) => {
			let message = await next();
			while (message.type === "sdk" && message.message?.type !== type) message = await next();
			return message;
		};
		const job = (session: string, deadline: string) => {
			say({ type: "open", session, persist: false, cwd: dir, tools: [{ name: "write_mock_questions" }] });
			say({ type: "send", session, content: [{ type: "text", text: `They are preparing for: ${deadline} (exam).` }] });
		};
		try {
			job("s1", "Midterm");
			assert.equal((await next()).type, "opened");
			assert.equal((await next()).message?.type, "system");
			assert.deepEqual([(await next()).message?.event?.type, (await next()).message?.event?.type], ["message_start", "message_delta"], "a model call's tokens, so the run keeps its cost");
			const call = await past("tool_call");
			assert.deepEqual([call.type, call.name], ["tool_call", "write_mock_questions"]);
			say({ type: "tool_result", id: call.id, content: [{ type: "text", text: "Saved." }], isError: false });
			assert.deepEqual((await past("result")).message?.subtype, "success");
			job("s2", SPRING_EXAM);
			assert.equal((await next()).type, "opened");
			assert.equal((await next()).message?.type, "system");
			say({ type: "interrupt", session: "s2" });
			assert.deepEqual((await past("result")).message?.subtype, "error_during_execution");
		} finally {
			helper.kill();
			fs.rmSync(dir, { recursive: true, force: true });
		}
	});
	it("calls the tool a seed message in a chat names, and replies with the tool's answer word for word", async () => {
		const dir = fs.mkdtempSync(path.join(os.tmpdir(), "layout-helper-"));
		const helper = spawn(process.execPath, [path.join(import.meta.dirname, "../../scripts/layout-helper.mjs")], { env: { ...process.env, LAYOUT_HELPER_DIR: dir }, stdio: ["pipe", "pipe", "inherit"] });
		const lines = createInterface({ input: helper.stdout })[Symbol.asyncIterator]();
		const say = (message: object) => helper.stdin.write(`${JSON.stringify(message)}\n`);
		type Out = { type: string; id?: string; name?: string; args?: unknown; message?: { type: string; subtype?: string; message?: { content: { type: string; text?: string }[] } } };
		const next = async () => JSON.parse((await lines.next()).value as string) as Out;
		const past = async (match: (message: Out) => boolean) => {
			let message = await next();
			while (!match(message)) message = await next();
			return message;
		};
		try {
			say({ type: "open", session: "s1", systemPrompt: "Use godspeed's workspace tools to read and update the learner's spaces." });
			assert.equal((await next()).type, "opened");
			say({ type: "send", session: "s1", content: [{ type: "text", text: `${SEED_CALL}${JSON.stringify({ name: "read_space", arguments: { space_id: "spc_1" } })}` }] });
			const call = await past((message) => message.type === "tool_call");
			assert.deepEqual([call.name, call.args], ["read_space", { space_id: "spc_1" }]);
			say({ type: "tool_result", id: call.id, content: [{ type: "text", text: '{"name":"Lab \\(x\\)"}' }], isError: false });
			const reply = await past((message) => message.message?.type === "assistant");
			const text = reply.message?.message?.content[0]?.text ?? "";
			assert.deepEqual(JSON.parse(Buffer.from(text, "base64url").toString("utf8")), { isError: false, texts: ['{"name":"Lab \\(x\\)"}'] });
			assert.equal((await past((message) => message.message?.type === "result")).message?.subtype, "success");
		} finally {
			helper.kill();
			fs.rmSync(dir, { recursive: true, force: true });
		}
	});
	it("fails immediately when signed out, even on TALK_HOLDS or TALK_ROUND in a chat", async () => {
		const dir = fs.mkdtempSync(path.join(os.tmpdir(), "layout-helper-"));
		const stateFile = path.join(dir, "agent-state");
		fs.writeFileSync(stateFile, "signed-out");
		const helper = spawn(process.execPath, [path.join(import.meta.dirname, "../../scripts/layout-helper.mjs")], {
			env: { ...process.env, LAYOUT_HELPER_DIR: dir, LAYOUT_AGENT_STATE: stateFile },
			stdio: ["pipe", "pipe", "inherit"],
		});
		const lines = createInterface({ input: helper.stdout })[Symbol.asyncIterator]();
		const say = (message: object) => helper.stdin.write(`${JSON.stringify(message)}\n`);
		type Out = { type: string; message?: { type: string; is_error?: boolean; result?: string } };
		const next = async () => JSON.parse((await lines.next()).value as string) as Out;
		const past = async (match: (message: Out) => boolean) => {
			let message = await next();
			while (!match(message)) message = await next();
			return message;
		};
		try {
			say({ type: "open", session: "s1", systemPrompt: "Use godspeed's workspace tools to read and update the learner's spaces." });
			assert.equal((await next()).type, "opened");
			for (const prompt of [TALK_HOLDS, TALK_ROUND]) {
				say({ type: "send", session: "s1", content: [{ type: "text", text: prompt }] });
				const result = await past((message) => message.message?.type === "result");
				assert.equal(result.message?.is_error, true);
				assert.match(result.message?.result ?? "", /Not logged in/);
			}
		} finally {
			helper.kill();
			fs.rmSync(dir, { recursive: true, force: true });
		}
	});
	it("keeps a plain chat on plain-chat replies on Turn 2 instead of hijacking into a scripted lesson", async () => {
		const dir = fs.mkdtempSync(path.join(os.tmpdir(), "layout-helper-"));
		const helper = spawn(process.execPath, [path.join(import.meta.dirname, "../../scripts/layout-helper.mjs")], { env: { ...process.env, LAYOUT_HELPER_DIR: dir }, stdio: ["pipe", "pipe", "inherit"] });
		const lines = createInterface({ input: helper.stdout })[Symbol.asyncIterator]();
		const say = (message: object) => helper.stdin.write(`${JSON.stringify(message)}\n`);
		type Out = { type: string; message?: { type: string; subtype?: string; message?: { content: { type: string; text?: string }[] } } };
		const next = async () => JSON.parse((await lines.next()).value as string) as Out;
		const turnEvents = async () => {
			const seen: Out[] = [];
			for (;;) {
				const message = await next();
				seen.push(message);
				if (message.type === "sdk" && message.message?.type === "result") return seen;
			}
		};
		try {
			say({ type: "open", session: "s1", systemPrompt: "Use godspeed's workspace tools to read and update the learner's spaces." });
			assert.equal((await next()).type, "opened");
			say({ type: "send", session: "s1", content: [{ type: "text", text: "What is due this week?" }] });
			const turn1 = await turnEvents();
			assert.equal(turn1.some((m) => m.type === "tool_call"), false);
			assert.match(turn1.find((m) => m.message?.type === "assistant")?.message?.message?.content[0]?.text ?? "", /Pop quiz: graphing/);

			// Sending a scripted lesson title on Turn 2 of a plain chat must stay in plain-chat mode.
			say({ type: "send", session: "s1", content: [{ type: "text", text: "Slope" }] });
			const turn2 = await turnEvents();
			assert.equal(turn2.some((m) => m.type === "tool_call"), false);
			assert.match(turn2.find((m) => m.message?.type === "assistant")?.message?.message?.content[0]?.text ?? "", /Pop quiz: graphing/);
		} finally {
			helper.kill();
			fs.rmSync(dir, { recursive: true, force: true });
		}
	});
});
