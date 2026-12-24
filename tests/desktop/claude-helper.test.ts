/**
 * godspeed's Claude helper (crates/runtime/src/claude/claude-helper.mjs) on a stand-in for the
 * Agent SDK's `query`: the JSON lines it speaks with the server, two sessions at once, a resume,
 * godspeed's tools through its in-process MCP server, a question that ends the turn, a permission
 * question, web search without one, the learner's own launch command, and the models Claude Code
 * offers. One test runs the real SDK on a stand-in Claude Code, to see what a job working in a
 * folder with a CLAUDE.md is started with and sent.
 */
import { test } from "node:test";
import assert from "node:assert/strict";
import * as fs from "node:fs";
import * as os from "node:os";
import * as path from "node:path";
import { PassThrough } from "node:stream";
import { createInterface } from "node:readline";
import { Client } from "@modelcontextprotocol/sdk/client/index.js";
import { InMemoryTransport } from "@modelcontextprotocol/sdk/inMemory.js";
import type { McpServer } from "@modelcontextprotocol/sdk/server/mcp.js";
import { buildAgentOptions, isIsolatedEnv, serve } from "../../crates/runtime/src/claude/claude-helper.mjs";

type Json = Record<string, unknown>;
type Hook = (input: Json, toolUseId: string, options: { signal: AbortSignal }) => Promise<Json>;
interface Options {
	sessionId?: string;
	resume?: string;
	mcpServers: { godspeed: { instance: McpServer } };
	hooks: { PostToolUse: { hooks: Hook[] }[] };
	canUseTool: (tool: string, input: Json, options: { signal: AbortSignal; toolUseID: string; mcpServer?: { name: string; source: string } }) => Promise<Json>;
	spawnClaudeCodeProcess?: (options: { command: string; args: string[]; cwd: string; env: NodeJS.ProcessEnv; signal: AbortSignal }) => { stdout: NodeJS.ReadableStream; once: (event: "exit", listener: () => void) => void };
	[key: string]: unknown;
}
interface UserMessage {
	message: { content: { type: string; text: string }[] };
}

const signal = () => new AbortController().signal;

/** Claude Code's tools that report after the turn, or ask the learner without showing what. */
const OWN_TOOLS_LEFT_OUT = ["Monitor", "SendMessage", "AskUserQuestion", "EnterPlanMode", "ExitPlanMode"];

/** A stand-in for the SDK's `query`: each user message plays a short turn named by its text. */
function stubQuery(
	seen: { options: Options[]; calls: string[] },
	init?: (options: Options) => Promise<unknown>,
) {
	return ({ prompt, options }: { prompt: AsyncIterable<UserMessage>; options: Options }) => {
		seen.options.push(options);
		let client: Client | undefined;
		async function tools() {
			if (!client) {
				const [server, ours] = InMemoryTransport.createLinkedPair();
				await options.mcpServers.godspeed.instance.connect(server);
				client = new Client({ name: "stub", version: "1.0.0" });
				await client.connect(ours);
			}
			return client;
		}
		const turns = (async function* () {
			for await (const user of prompt) {
				const text = user.message.content[0]?.text;
				yield { type: "system", subtype: "init", session_id: options.sessionId ?? options.resume };
				if (text === "quiz") {
					const mcp = await tools();
					const listed = await mcp.listTools();
					const result = await mcp.callTool({ name: "quiz", arguments: { question: "2 + 2?" }, _meta: { "claudecode/toolUseId": "toolu_q" } });
					const hook = options.hooks.PostToolUse[0]!.hooks[0]!;
					const after = await hook({ hook_event_name: "PostToolUse", tool_use_id: "toolu_q" }, "toolu_q", { signal: signal() });
					const other = await hook({ hook_event_name: "PostToolUse", tool_use_id: "toolu_other" }, "toolu_other", { signal: signal() });
					yield { type: "result", subtype: "success", listed, result, after, other };
				} else if (text === "bash") {
					const own = await options.canUseTool("mcp__godspeed__quiz", { question: "?" }, { signal: signal(), toolUseID: "toolu_g", mcpServer: { name: "godspeed", source: "sdk" } });
					const search = await options.canUseTool("WebSearch", { query: "limits" }, { signal: signal(), toolUseID: "toolu_w" });
					const bg = await options.canUseTool("Bash", { command: "sleep 10", run_in_background: true }, { signal: signal(), toolUseID: "toolu_bg" });
					const stringFalse = await options.canUseTool("Bash", { command: "pwd", run_in_background: "false" }, { signal: signal(), toolUseID: "toolu_sf" });
					const decision = await options.canUseTool("Bash", { command: "ls" }, { signal: signal(), toolUseID: "toolu_b" });
					yield { type: "result", subtype: "success", own, search, bg, stringFalse, decision };
				} else {
					yield { type: "stream_event", event: { type: "content_block_delta", delta: { type: "text_delta", text: `echo ${text}` } } };
					yield { type: "result", subtype: "success" };
				}
			}
		})();
		return Object.assign(turns, {
			initializationResult: () => (init ? init(options) : Promise.resolve({})),
			interrupt: async () => void seen.calls.push("interrupt"),
			setModel: async (model: string) => {
				seen.calls.push(`model ${model}`);
				if (model === "restricted") throw new Error("Model restricted is restricted by your organization's settings");
			},
			applyFlagSettings: async (settings: Json) => {
				seen.calls.push(`settings ${JSON.stringify(settings)}`);
				if (settings.effortLevel === "restricted") throw new Error("Effort restricted is not allowed");
			},
			close: () => {
				seen.calls.push("close");
				if (options.pathToClaudeCodeExecutable === "/throw-close/claude") throw new Error("close failed");
			},
			supportedModels: async () => {
				if (options.pathToClaudeCodeExecutable === "/missing/claude") throw new Error("Claude Code executable not found at /missing/claude");
				return [{ value: "default", resolvedModel: "claude-opus-5-5", displayName: "Default (recommended)", description: "Opus 5.5 · Best for everyday, complex tasks" }];
			},
		});
	};
}

/** The helper on in-memory pipes: `send` writes a line to it, `next` reads its next line. */
function helper(init?: (options: Options) => Promise<unknown>) {
	const seen = { options: [] as Options[], calls: [] as string[] };
	const input = new PassThrough();
	const output = new PassThrough();
	// The stand-in plays only what the helper uses of the SDK's query.
	serve({ input, output, query: stubQuery(seen, init) as unknown as NonNullable<Parameters<typeof serve>[0]["query"]> });
	const lines: Json[] = [];
	const waiters: ((line: Json) => void)[] = [];
	createInterface({ input: output }).on("line", (line) => {
		const message = JSON.parse(line) as Json;
		const waiter = waiters.shift();
		if (waiter) waiter(message);
		else lines.push(message);
	});
	return {
		seen,
		send: (message: Json) => input.write(`${JSON.stringify(message)}\n`),
		next: () => new Promise<Json>((resolve) => (lines.length ? resolve(lines.shift()!) : waiters.push(resolve))),
	};
}

const QUIZ = { name: "quiz", description: "Show the learner one quiz question.", inputSchema: { type: "object", properties: { question: { type: "string" } }, required: ["question"] } };
const open = (session: string, extra: Json) => ({ type: "open", session, cwd: "/work", readDirs: [], model: "claude-sonnet-5-5", resume: null, persist: true, systemPrompt: "You are a tutor.", tools: [QUIZ], ...extra });

test("two sessions open at once, one new and one resumed, each with its own options", async () => {
	const { seen, send, next } = helper();
	send(open("s1", { claudePath: "/bin/claude", readDirs: ["/data/chats/c1"] }));
	send(open("s2", { resume: "sess-old", launcher: "my-launcher --", effort: "high" }));
	const first = await next();
	const second = await next();
	assert.equal(first.type, "opened");
	assert.match(String(first.nativeId), /^[0-9a-f-]{36}$/);
	assert.deepEqual(second, { type: "opened", session: "s2", nativeId: "sess-old" });
	const [fresh, resumed] = seen.options;
	assert.equal(fresh!.sessionId, first.nativeId, "a new session's id is chosen up front");
	assert.equal(fresh!.resume, undefined);
	assert.equal(resumed!.resume, "sess-old");
	assert.equal(resumed!.sessionId, undefined);
	assert.deepEqual(fresh!.additionalDirectories, ["/data/chats/c1"], "the learner's files are read there without asking");
	assert.deepEqual(resumed!.additionalDirectories, []);
	assert.equal(fresh!.effort, undefined, "no effort is the model's own default");
	assert.equal(resumed!.effort, "high");
	for (const options of [fresh!, resumed!]) {
		assert.deepEqual(options.settingSources, []);
		assert.deepEqual(options.settings, { autoMemoryEnabled: false }, "Claude Code's own memory is off in a lesson");
		assert.equal(options.strictMcpConfig, true);
		assert.deepEqual(options.tools, ["Bash", "Read", "Write", "Edit", "WebSearch", "WebFetch"]);
		assert.deepEqual(options.disallowedTools, ["ToolSearch", "WaitForMcpServers"]);
		assert.equal(options.title, "godspeed");
		assert.equal((options.env as Record<string, string | undefined>).CLAUDE_CODE_DISABLE_ADVISOR_TOOL, "1");
		assert.equal((options.env as Record<string, string | undefined>).CLAUDE_CODE_DISABLE_TERMINAL_TITLE, "1");
		assert.equal(options.allowedTools, undefined, "an allowed tool would never reach canUseTool");
		assert.equal(options.permissionMode, "default");
		assert.equal(options.includePartialMessages, true);
		assert.deepEqual(options.systemPrompt, { type: "preset", preset: "claude_code", append: "You are a tutor." });
	}
	send(open("s3", { claudePath: "/bin/claude", builtinTools: ["WebSearch"] }));
	await next();
	assert.deepEqual(seen.options[2]!.tools, ["WebSearch"], "researcher job allows only WebSearch");
	assert.deepEqual(seen.options[2]!.disallowedTools, ["ToolSearch", "WaitForMcpServers"]);
	assert.deepEqual(seen.options[2]!.systemPrompt, { type: "preset", preset: "claude_code", append: "You are a tutor." });

	send(open("s4", { claudePath: "/bin/claude", builtinTools: [] }));
	await next();
	assert.deepEqual(seen.options[3]!.tools, [], "MCP-only job allows zero built-in tools");
	assert.equal(seen.options[3]!.systemPrompt, "You are a tutor.", "MCP-only job uses plain string systemPrompt without the coding preset");

	assert.equal(fresh!.pathToClaudeCodeExecutable, "/bin/claude");
	assert.equal(resumed!.pathToClaudeCodeExecutable, undefined);
	assert.equal(typeof resumed!.spawnClaudeCodeProcess, "function");

	// Each session's turns come back under its own name.
	send({ type: "send", session: "s1", content: [{ type: "text", text: "one" }] });
	send({ type: "send", session: "s2", content: [{ type: "text", text: "two" }] });
	const replies = await Promise.all(Array.from({ length: 6 }, next));
	const texts = replies.map((line) => [line.session, (line.message as Json).type]);
	assert.deepEqual(texts.filter(([session]) => session === "s1"), [["s1", "system"], ["s1", "stream_event"], ["s1", "result"]]);
	assert.deepEqual(texts.filter(([session]) => session === "s2"), [["s2", "system"], ["s2", "stream_event"], ["s2", "result"]]);

	send({ type: "interrupt", session: "s1" });
	send({ type: "model", session: "s2", model: "claude-opus-5-5" });
	send({ type: "effort", session: "s2", effort: "max" });
	send({ type: "effort", session: "s2", effort: null });
	send({ type: "close", session: "s1" });
	assert.deepEqual(await next(), { type: "closed", session: "s1" });
	assert.deepEqual(seen.calls, ["interrupt", "model claude-opus-5-5", 'settings {"effortLevel":"max"}', 'settings {"effortLevel":null}', "close"]);
	send({ type: "send", session: "s1", content: [] });
	assert.deepEqual(await next(), { type: "error", session: "s1", message: "no open session s1" });
});

test("a refused model or effort is told as refused, never as an error, and the session answers on", async () => {
	const { send, next } = helper();
	send(open("s1", { claudePath: "/bin/claude" }));
	await next();
	send({ type: "model", session: "s1", model: "restricted" });
	assert.deepEqual(await next(), { type: "refused", change: "model", session: "s1", message: "Model restricted is restricted by your organization's settings" });
	send({ type: "effort", session: "s1", effort: "restricted" });
	assert.deepEqual(await next(), { type: "refused", change: "effort", session: "s1", message: "Effort restricted is not allowed" });
	send({ type: "send", session: "s1", content: [{ type: "text", text: "one" }] });
	const reply = [await next(), await next(), await next()];
	assert.deepEqual(reply.map((line) => [line.type, (line.message as Json).type]), [["sdk", "system"], ["sdk", "stream_event"], ["sdk", "result"]]);
});

test("a godspeed tool call goes to the server, and its answer can end the turn", async () => {
	const { send, next } = helper();
	send(open("s1", { claudePath: "/bin/claude" }));
	await next();
	send({ type: "send", session: "s1", content: [{ type: "text", text: "quiz" }] });
	assert.equal(((await next()).message as Json).subtype, "init");
	const call = await next();
	assert.deepEqual(call, { type: "tool_call", session: "s1", toolUseId: "toolu_q", name: "quiz", args: { question: "2 + 2?" }, id: call.id });
	send({ type: "tool_result", id: call.id, content: [{ type: "text", text: "Shown to the learner." }], isError: false, endTurn: true });
	const result = (await next()).message as { listed: { tools: Json[] }; result: Json; after: Json; other: Json };
	assert.deepEqual(result.listed.tools, [{ ...QUIZ, _meta: { "anthropic/alwaysLoad": true } }], "the schema as godspeed wrote it, always loaded");
	assert.deepEqual(result.result.content, [{ type: "text", text: "Shown to the learner." }]);
	assert.equal(result.after.continue, false, "the question's PostToolUse hook stops the turn");
	assert.deepEqual(result.other, {}, "other tools go on");
});

test("a permission question waits for the learner's answer, and godspeed's own tools and web search never ask", async () => {
	const { send, next } = helper();
	send(open("s1", { claudePath: "/bin/claude" }));
	await next();
	send({ type: "send", session: "s1", content: [{ type: "text", text: "bash" }] });
	await next();
	const askedStringFalse = await next();
	assert.deepEqual(askedStringFalse, { type: "approval", session: "s1", tool: "Bash", input: { command: "pwd", run_in_background: "false" }, toolUseId: "toolu_sf", id: askedStringFalse.id });
	send({ type: "approval", id: askedStringFalse.id, allow: true });
	const asked = await next();
	assert.deepEqual(asked, { type: "approval", session: "s1", tool: "Bash", input: { command: "ls" }, toolUseId: "toolu_b", id: asked.id });
	send({ type: "approval", id: asked.id, allow: false, message: "The learner did not allow this." });
	const result = (await next()).message as Json;
	assert.deepEqual(result.own, { behavior: "allow", updatedInput: { question: "?" } });
	assert.deepEqual(result.search, { behavior: "allow", updatedInput: { query: "limits" } }, "asked before Bash, it never reached the learner");
	assert.deepEqual(result.bg, { behavior: "deny", message: "Run this command in the foreground." }, "background Bash is refused in isolated mode without asking");
	assert.deepEqual(result.stringFalse, { behavior: "allow", updatedInput: { command: "pwd", run_in_background: "false" } }, "string 'false' is not treated as boolean true");
	assert.deepEqual(result.decision, { behavior: "deny", message: "The learner did not allow this." });
});

test("an aborted MCP tool call returns a readable error message", async () => {
	const { seen, send, next } = helper();
	send(open("s1", { claudePath: "/bin/claude" }));
	await next();
	const mcpServer = seen.options[0]!.mcpServers.godspeed.instance;
	// Drive the server's registered tools/call handler directly with a controllable AbortSignal.
	const controller = new AbortController();
	const handlers = (mcpServer.server as unknown as { _requestHandlers: Map<string, (req: Json, extra: { signal: AbortSignal }) => Promise<Json>> })._requestHandlers;
	const callHandler = handlers.get("tools/call")!;
	const pending = callHandler(
		{ method: "tools/call", params: { name: "quiz", arguments: { question: "2 + 2?" }, _meta: { "claudecode/toolUseId": "toolu_abort" } } },
		{ signal: controller.signal },
	);
	const call = await next();
	assert.equal(call.type, "tool_call");
	controller.abort();
	const reply = await pending;
	assert.deepEqual(reply, { content: [{ type: "text", text: "Stopped by the learner before this finished." }], isError: true });

	// An already-aborted signal resolves immediately without writing a tool_call.
	const preAborted = new AbortController();
	preAborted.abort();
	const immediate = await callHandler(
		{ method: "tools/call", params: { name: "quiz", arguments: { question: "already cancelled" }, _meta: { "claudecode/toolUseId": "toolu_pre" } } },
		{ signal: preAborted.signal },
	);
	assert.deepEqual(immediate, { content: [{ type: "text", text: "Stopped by the learner before this finished." }], isError: true });
});

test("open waits for initializationResult, reports failures, and handles close while opening", async () => {
	let failInit = false;
	let releasePending: (() => void) | undefined;
	let rejectPending: ((err: Error) => void) | undefined;
	const { seen, send, next } = helper((options) => {
		if (failInit) return Promise.reject(new Error("Claude Code executable not found at /bad/claude"));
		if (options.pathToClaudeCodeExecutable === "/slow/claude") {
			return new Promise<void>((resolve) => {
				releasePending = resolve;
			});
		}
		if (options.pathToClaudeCodeExecutable === "/slow-fail/claude") {
			return new Promise<void>((_, reject) => {
				rejectPending = reject;
			});
		}
		return Promise.resolve({});
	});

	failInit = true;
	send(open("s_fail", { claudePath: "/bad/claude" }));
	assert.deepEqual(await next(), { type: "error", session: "s_fail", message: "Claude Code executable not found at /bad/claude" });
	assert.deepEqual(seen.calls, ["close"]);
	send({ type: "send", session: "s_fail", content: [] });
	assert.deepEqual(await next(), { type: "error", session: "s_fail", message: "no open session s_fail" });

	failInit = false;
	send(open("s_close", { claudePath: "/slow/claude" }));
	// Close arrives before initializationResult settles (late resolve).
	send({ type: "close", session: "s_close" });
	assert.deepEqual(await next(), { type: "closed", session: "s_close" });
	assert.deepEqual(seen.calls, ["close", "close"]);
	releasePending?.();
	await new Promise((resolve) => setTimeout(resolve, 20));
	send({ type: "send", session: "s_close", content: [] });
	assert.deepEqual(await next(), { type: "error", session: "s_close", message: "no open session s_close" });

	// Close arrives before initializationResult rejects (no spurious error or second close).
	send(open("s_close_err", { claudePath: "/slow-fail/claude" }));
	send({ type: "close", session: "s_close_err" });
	assert.deepEqual(await next(), { type: "closed", session: "s_close_err" });
	assert.deepEqual(seen.calls, ["close", "close", "close"]);
	rejectPending?.(new Error("aborted after close"));
	await new Promise((resolve) => setTimeout(resolve, 20));
	send({ type: "send", session: "s_close_err", content: [] });
	assert.deepEqual(await next(), { type: "error", session: "s_close_err", message: "no open session s_close_err" });

	// A query whose close() throws during open error or explicit close must not crash the helper.
	failInit = true;
	send(open("s_throw_fail", { claudePath: "/throw-close/claude" }));
	assert.deepEqual(await next(), { type: "error", session: "s_throw_fail", message: "Claude Code executable not found at /bad/claude" });
	failInit = false;
	send(open("s_throw_close", { claudePath: "/throw-close/claude" }));
	assert.equal((await next()).type, "opened");
	send({ type: "close", session: "s_throw_close" });
	assert.deepEqual(await next(), { type: "closed", session: "s_throw_close" });
});

test("the learner's own command starts Claude Code with the SDK's arguments after it", { skip: process.platform === "win32" }, async () => {
	const { seen, send, next } = helper();
	send(open("s1", { launcher: "echo launched" }));
	await next();
	const child = seen.options[0]!.spawnClaudeCodeProcess!({ command: "claude", args: ["--model", "a b"], cwd: "/", env: process.env, signal: signal() });
	let out = "";
	child.stdout.on("data", (data: Buffer) => (out += data));
	await new Promise<void>((resolve) => child.once("exit", resolve));
	assert.equal(out, "launched --model a b\n");
});

test("a job in a folder that holds a CLAUDE.md and an AGENTS.md starts Claude Code with no setting sources, and sends neither", { skip: process.platform === "win32" }, async () => {
	// A job reads no CLAUDE.md or AGENTS.md from the folders around it.
	const dir = fs.mkdtempSync(path.join(os.tmpdir(), "gs-helper-job-"));
	const folder = path.join(dir, "job");
	fs.mkdirSync(folder, { recursive: true });
	const RULE = "Folder rule: answer in French.";
	for (const file of [path.join(dir, "CLAUDE.md"), path.join(folder, "CLAUDE.md"), path.join(folder, "AGENTS.md")]) fs.writeFileSync(file, RULE);
	// The stand-in Claude Code keeps its arguments and what it was sent for half a second, then quits.
	const seenFile = path.join(dir, "seen.json");
	const standIn = path.join(dir, "claude.mjs");
	fs.writeFileSync(standIn, `import * as fs from "node:fs";\nlet sent = "";\nprocess.stdin.on("data", (data) => (sent += data));\nsetTimeout(() => { fs.writeFileSync(${JSON.stringify(seenFile)}, JSON.stringify({ args: process.argv.slice(2), sent })); process.exit(0); }, 500);\n`);
	const input = new PassThrough();
	const output = new PassThrough();
	serve({ input, output });
	const say = (message: Json) => input.write(`${JSON.stringify(message)}\n`);
	try {
		say(open("j1", { cwd: folder, persist: false, launcher: `"${process.execPath}" "${standIn}"` }));
		say({ type: "send", session: "j1", content: [{ type: "text", text: "Make the notes." }] });
		for (let tries = 0; !fs.existsSync(seenFile); tries++) {
			assert.ok(tries < 200, "the stand-in Claude Code never started");
			await new Promise((done) => setTimeout(done, 50));
		}
		const seen = JSON.parse(fs.readFileSync(seenFile, "utf8")) as { args: string[]; sent: string };
		assert.ok(seen.args.includes("--setting-sources="), `no setting sources, so no CLAUDE.md is read: ${seen.args.join(" ")}`);
		const settings = seen.args[seen.args.indexOf("--settings") + 1];
		assert.deepEqual(JSON.parse(settings ?? "null"), { autoMemoryEnabled: false }, "the job's Claude Code keeps no memory folder");
		assert.ok(seen.sent.includes("Make the notes."), "the job's request was sent");
		assert.ok(!JSON.stringify(seen).includes(RULE), "nothing of the folder's files is sent");
	} finally {
		say({ type: "close", session: "j1" });
		fs.rmSync(dir, { recursive: true, force: true });
	}
});

test("a models question starts Claude Code with no input or settings of the learner's, answers its list and closes it", async () => {
	const { seen, send, next } = helper();
	send({ type: "models", id: "m1", claudePath: "/bin/claude" });
	assert.deepEqual(await next(), { type: "models", id: "m1", models: [{ value: "default", resolvedModel: "claude-opus-5-5", displayName: "Default (recommended)", description: "Opus 5.5 · Best for everyday, complex tasks" }] });
	const [options] = seen.options;
	assert.deepEqual(options!.settingSources, []);
	assert.deepEqual(options!.settings, { autoMemoryEnabled: false });
	assert.equal(options!.persistSession, false);
	assert.equal(options!.strictMcpConfig, true);
	assert.deepEqual(options!.tools, []);
	assert.deepEqual(options!.disallowedTools, ["ToolSearch", "WaitForMcpServers"]);
	assert.equal(options!.title, "godspeed");
	assert.equal(options!.pathToClaudeCodeExecutable, "/bin/claude");
	assert.deepEqual(seen.calls, ["close"]);
	send({ type: "models", id: "m2", claudePath: "/missing/claude" });
	assert.deepEqual(await next(), { type: "models", id: "m2", error: "Claude Code executable not found at /missing/claude" });
});

test("useOwnTools enables user skills, plugins, and MCP servers while excluding CLAUDE.md, outputStyle, and user hooks", async () => {
	const { seen, send, next } = helper();
	send(open("s_own", { claudePath: "/bin/claude", useOwnTools: true }));
	await next();
	const options = seen.options[0]!;
	assert.deepEqual(options.settingSources, ["user"]);
	assert.equal(options.strictMcpConfig, false);
	assert.deepEqual(options.settings, { autoMemoryEnabled: false, outputStyle: "default" }, "autoMemory stays off and user outputStyle is overridden to default");
	assert.deepEqual(options.managedSettings, { allowManagedHooksOnly: true, allowedHttpHookUrls: [], httpHookAllowedEnvVars: [] }, "user shell and HTTP hooks stay off while SDK hooks still run");
	assert.equal("tools" in options, false, "own-tools mode keeps Claude Code's own built-in tools");
	assert.deepEqual(options.disallowedTools, OWN_TOOLS_LEFT_OUT, "ToolSearch and user skills remain available in own-tools mode, and nothing that reports after the turn or asks without its question");
	assert.equal(options.title, "godspeed");
	const env = options.env as Record<string, string | undefined>;
	assert.equal(env.CLAUDE_CODE_DISABLE_CLAUDE_MDS, "1");
	assert.equal(env.CLAUDE_CODE_DISABLE_ADVISOR_TOOL, "1");
	assert.equal(env.CLAUDE_CODE_DISABLE_TERMINAL_TITLE, "1");

	// A user-configured MCP tool still goes through approval; godspeed's own SDK tool still runs directly.
	const ownSdk = await options.canUseTool("mcp__godspeed__quiz", { question: "?" }, { signal: signal(), toolUseID: "toolu_sdk", mcpServer: { name: "godspeed", source: "sdk" } });
	assert.deepEqual(ownSdk, { behavior: "allow", updatedInput: { question: "?" } });

	const userMcpPromise = options.canUseTool("mcp__github__search_code", { query: "malloc" }, { signal: signal(), toolUseID: "toolu_ext", mcpServer: { name: "github", source: "user" } });
	const asked = await next();
	assert.deepEqual(asked, { type: "approval", session: "s_own", tool: "mcp__github__search_code", input: { query: "malloc" }, toolUseId: "toolu_ext", id: asked.id });
	send({ type: "approval", id: asked.id, allow: true });
	assert.deepEqual(await userMcpPromise, { behavior: "allow", updatedInput: { query: "malloc" } });

	// The timeout signal turns a question to the learner into a failed check instead of a hang.
	const bgBash = await options.canUseTool("Bash", { command: "sleep 10", run_in_background: true }, { signal: AbortSignal.timeout(1000), toolUseID: "toolu_bg_own" });
	assert.deepEqual(bgBash, { behavior: "deny", message: "Run this command in the foreground." }, "a background command would report after the turn, so it is refused in own-tools mode too");
});

test("GODSPEED_ISOLATE_AGENT forces isolated options and built-in allow-list even when useOwnTools is requested", () => {
	assert.equal(isIsolatedEnv({}), false);
	assert.equal(isIsolatedEnv({ GODSPEED_ISOLATE_AGENT: "0" }), false);
	assert.equal(isIsolatedEnv({ GODSPEED_ISOLATE_AGENT: "1" }), true);
	assert.equal(isIsolatedEnv({ GODSPEED_ISOLATE_AGENT: "true" }), true);
	assert.equal(isIsolatedEnv({ GODSPEED_ISOLATE_AGENT: "YES" }), true);

	const enabled: Json = buildAgentOptions({ claudePath: "/bin/claude", useOwnTools: true }, "s1", { PATH: "/usr/bin" });
	assert.deepEqual(enabled.settingSources, ["user"]);
	assert.equal(enabled.strictMcpConfig, false);
	assert.deepEqual(enabled.settings, { autoMemoryEnabled: false, outputStyle: "default" });
	assert.deepEqual(enabled.managedSettings, { allowManagedHooksOnly: true, allowedHttpHookUrls: [], httpHookAllowedEnvVars: [] });
	assert.equal("tools" in enabled, false);
	assert.deepEqual(enabled.disallowedTools, OWN_TOOLS_LEFT_OUT);
	assert.equal(enabled.title, "godspeed");
	assert.deepEqual(enabled.env, {
		PATH: "/usr/bin",
		// Claude Code waits for its helpers and starts no turn by itself, which godspeed would not show.
		CLAUDE_CODE_DISABLE_BACKGROUND_TASKS: "1",
		CLAUDE_CODE_DISABLE_CRON: "1",
		CLAUDE_CODE_DISABLE_WORKFLOWS: "1",
		CLAUDE_CODE_DISABLE_CLAUDE_MDS: "1",
		CLAUDE_CODE_DISABLE_ADVISOR_TOOL: "1",
		CLAUDE_CODE_DISABLE_TERMINAL_TITLE: "1",
	});

	const isolated: Json = buildAgentOptions({ claudePath: "/bin/claude", useOwnTools: true }, "s1", { PATH: "/usr/bin", GODSPEED_ISOLATE_AGENT: "1" });
	assert.deepEqual(isolated.settingSources, []);
	assert.equal(isolated.strictMcpConfig, true);
	assert.deepEqual(isolated.settings, { autoMemoryEnabled: false });
	assert.equal("managedSettings" in isolated, false);
	assert.deepEqual(isolated.tools, ["Bash", "Read", "Write", "Edit", "WebSearch", "WebFetch"]);
	assert.deepEqual(isolated.disallowedTools, ["ToolSearch", "WaitForMcpServers"]);
	assert.equal(isolated.title, "godspeed");
	assert.deepEqual(isolated.env, {
		PATH: "/usr/bin",
		GODSPEED_ISOLATE_AGENT: "1",
		CLAUDE_CODE_DISABLE_ADVISOR_TOOL: "1",
		CLAUDE_CODE_DISABLE_TERMINAL_TITLE: "1",
	});

	const job: Json = buildAgentOptions({ claudePath: "/bin/claude", useOwnTools: false, builtinTools: ["WebSearch"] }, "j1", { PATH: "/usr/bin" });
	assert.deepEqual(job.tools, ["WebSearch"]);
	assert.deepEqual(job.disallowedTools, ["ToolSearch", "WaitForMcpServers"]);
});

test("webSearch: false leaves WebSearch out with and without the learner's own tools, and keeps WebFetch", () => {
	const env = { PATH: "/usr/bin" };
	const own: Json = buildAgentOptions({ claudePath: "/bin/claude", useOwnTools: true, webSearch: false }, "s1", env);
	assert.equal("tools" in own, false);
	assert.deepEqual(own.disallowedTools, [...OWN_TOOLS_LEFT_OUT, "WebSearch"]);
	const isolated: Json = buildAgentOptions({ claudePath: "/bin/claude", webSearch: false }, "s1", env);
	assert.deepEqual(isolated.tools, ["Bash", "Read", "Write", "Edit", "WebFetch"]);
	assert.deepEqual(isolated.disallowedTools, ["ToolSearch", "WaitForMcpServers"]);
});

test("a session opened with webSearch: false starts Claude Code without WebSearch", async () => {
	const { seen, send, next } = helper();
	send(open("s_no_web", { claudePath: "/bin/claude", webSearch: false }));
	await next();
	assert.deepEqual(seen.options[0]!.tools, ["Bash", "Read", "Write", "Edit", "WebFetch"]);
});
