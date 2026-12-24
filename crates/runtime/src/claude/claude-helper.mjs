// godspeed's Claude helper. The godspeed server runs it with the learner's own Node and speaks
// to it in JSON lines over stdin and stdout (crates/runtime/src/claude/protocol.rs). Each
// session is one Agent SDK query on the learner's own Claude Code, with godspeed's tools served
// in-process; every tool call and permission question goes to the server and waits for its answer.
// It also answers which models Claude Code offers.
// scripts/build-claude-helper.mjs bundles this file with the SDK into the app.
import { spawn } from "node:child_process";
import { randomUUID } from "node:crypto";
import { realpathSync } from "node:fs";
import { tmpdir } from "node:os";
import { createInterface } from "node:readline";
import { pathToFileURL } from "node:url";
import { query as sdkQuery } from "@anthropic-ai/claude-agent-sdk";
import { McpServer } from "@modelcontextprotocol/sdk/server/mcp.js";
import { CallToolRequestSchema, ListToolsRequestSchema } from "@modelcontextprotocol/sdk/types.js";

/** The MCP server godspeed's tools live on; Claude Code names them `mcp__godspeed__<tool>`. */
const TOOL_SERVER = "godspeed";

/** Env var that forces isolated agent sessions (mirrored by `ISOLATE_ENV` in `crates/runtime/src/session.rs`). */
const ISOLATE_ENV = "GODSPEED_ISOLATE_AGENT";

/** Claude Code's own memory stays off: godspeed's remember and forget notes are the teacher's only
 *  memory, and no session leaves a memory folder in the learner's ~/.claude/projects. */
const SETTINGS = { autoMemoryEnabled: false };

/** Fixed title passed to the SDK so Claude Code does not fire background Haiku title calls. */
const SESSION_TITLE = "godspeed";

/** Claude Code's own web search. */
const WEB_SEARCH_TOOL = "WebSearch";

/** Built-in Claude Code tools allowed in an isolated lesson session. */
const ISOLATED_LESSON_TOOLS = ["Bash", "Read", "Write", "Edit", WEB_SEARCH_TOOL, "WebFetch"];

/** Built-in tools blocked in isolated mode so deferred tool search is never advertised. */
const ISOLATED_DISALLOWED_TOOLS = ["ToolSearch", "WaitForMcpServers"];

/** Built-in tools blocked in own-tools mode. Monitor watches in the background, and SendMessage
 *  resumes a finished subagent there: both report in a turn Claude Code starts by itself. The rest
 *  ask the learner through a permission question, which shows neither the question nor the plan:
 *  godspeed's `ask_user_question` and `propose_plan` do that work with a card of their own. */
const OWN_TOOLS_DISALLOWED_TOOLS = ["Monitor", "SendMessage", "AskUserQuestion", "EnterPlanMode", "ExitPlanMode"];

/** Env flags of own-tools mode that keep all work inside the turn godspeed started. It shows no
 *  turn Claude Code starts by itself, so a report that arrives later would be lost. */
const NO_LATER_TURNS = {
	CLAUDE_CODE_DISABLE_BACKGROUND_TASKS: "1",
	CLAUDE_CODE_DISABLE_CRON: "1",
	CLAUDE_CODE_DISABLE_WORKFLOWS: "1",
};

/**
 * One session's input: the SDK reads the learner's messages from it as they come. Each session
 * has its own, made before its query starts; one shared between queries hung a resumed session.
 */
function inputQueue() {
	const items = [];
	let wake = null;
	let ended = false;
	const ring = () => {
		wake?.();
		wake = null;
	};
	return {
		push(item) {
			items.push(item);
			ring();
		},
		end() {
			ended = true;
			ring();
		},
		async *[Symbol.asyncIterator]() {
			for (;;) {
				while (!items.length && !ended) await new Promise((resolve) => (wake = resolve));
				if (!items.length) return;
				yield items.shift();
			}
		},
	};
}

/** Quotes one argument for cmd.exe running a `.cmd` file, which reads it twice (as cross-spawn does). */
function cmdArgument(arg) {
	const quoted = `"${arg.replace(/(\\*)"/g, '$1$1\\"').replace(/(\\*)$/, "$1$1")}"`;
	return quoted.replace(/[()\][%!^"`<>&|;, *?]/g, "^^^$&");
}

/** Starts Claude Code through the learner's own command, with the SDK's arguments after it. */
function launcher(command) {
	return ({ args, cwd, env, signal }) => {
		const child =
			process.platform === "win32"
				? spawn(process.env.ComSpec ?? "cmd.exe", ["/d", "/s", "/c", `"${command} ${args.map(cmdArgument).join(" ")}"`], { cwd, env, signal, windowsVerbatimArguments: true, windowsHide: true })
				: spawn("/bin/sh", ["-c", `${command} "$@"`, "sh", ...args], { cwd, env, signal });
		child.stderr.on("data", (data) => process.stderr.write(`[claude launcher] ${data}`));
		return child;
	};
}

/**
 * True when `GODSPEED_ISOLATE_AGENT` forces isolated sessions (no user skills, plugins, or MCP
 * servers), used by automated tests and sandboxes.
 * @param {Record<string, string | undefined>} [env]
 */
export function isIsolatedEnv(env = process.env) {
	const flag = String(env?.[ISOLATE_ENV] ?? "").trim().toLowerCase();
	return flag === "1" || flag === "true" || flag === "yes";
}

/**
 * What a query starts Claude Code with:
 * - Isolated mode (`!useOwnTools` or `GODSPEED_ISOLATE_AGENT`): no setting sources, strict MCP
 *   config, `autoMemoryEnabled: false`, an explicit built-in `tools` allow-list (`builtinTools`
 *   when supplied, otherwise `ISOLATED_LESSON_TOOLS`), `disallowedTools: ["ToolSearch",
 *   "WaitForMcpServers"]`, `title: "godspeed"`, and env flags disabling advisor tool and terminal
 *   title calls.
 * - Own-tools mode (`useOwnTools: true` and not isolated by env): loads user skills, plugins, and
 *   user MCP servers (`settingSources: ["user"]`, `strictMcpConfig: false`) while keeping
 *   `CLAUDE.md` files, user `outputStyle`, and user shell or HTTP hooks out of lessons so only
 *   godspeed's own SDK hooks run. Keeps Claude Code's own built-in tools and `ToolSearch`, except
 *   what would report after the turn has ended or ask without showing its question
 *   (`OWN_TOOLS_DISALLOWED_TOOLS`, `NO_LATER_TURNS`).
 * - `webSearch: false` (the learner switched web search off) leaves `WebSearch` out in both modes.
 *   `WebFetch` stays, for a link the learner gives.
 * @param {{ claudePath?: string; launcher?: string; useOwnTools?: boolean; builtinTools?: string[] | null; webSearch?: boolean }} options
 * @param {string} label
 * @param {Record<string, string | undefined>} [env]
 */
export function buildAgentOptions({ claudePath, launcher: command, useOwnTools = false, builtinTools, webSearch = true }, label, env = process.env) {
	const allowOwn = Boolean(useOwnTools) && !isIsolatedEnv(env);
	const common = {
		title: SESSION_TITLE,
		stderr: (data) => process.stderr.write(`[claude ${label}] ${data}`),
		...(command ? { spawnClaudeCodeProcess: launcher(command) } : { pathToClaudeCodeExecutable: claudePath }),
	};
	if (allowOwn) {
		return {
			...common,
			settingSources: ["user"],
			settings: { ...SETTINGS, outputStyle: "default" },
			managedSettings: { allowManagedHooksOnly: true, allowedHttpHookUrls: [], httpHookAllowedEnvVars: [] },
			strictMcpConfig: false,
			disallowedTools: webSearch ? [...OWN_TOOLS_DISALLOWED_TOOLS] : [...OWN_TOOLS_DISALLOWED_TOOLS, WEB_SEARCH_TOOL],
			env: {
				...env,
				...NO_LATER_TURNS,
				CLAUDE_CODE_DISABLE_CLAUDE_MDS: "1",
				CLAUDE_CODE_DISABLE_ADVISOR_TOOL: "1",
				CLAUDE_CODE_DISABLE_TERMINAL_TITLE: "1",
			},
		};
	}
	return {
		...common,
		settingSources: [],
		settings: { ...SETTINGS },
		strictMcpConfig: true,
		tools: (Array.isArray(builtinTools) ? builtinTools : ISOLATED_LESSON_TOOLS).filter((tool) => webSearch || tool !== WEB_SEARCH_TOOL),
		disallowedTools: [...ISOLATED_DISALLOWED_TOOLS],
		env: {
			...env,
			CLAUDE_CODE_DISABLE_ADVISOR_TOOL: "1",
			CLAUDE_CODE_DISABLE_TERMINAL_TITLE: "1",
		},
	};
}

const errorText = (err) => (err instanceof Error ? err.message : String(err));

/** Closes an SDK query without letting a teardown error crash the shared helper process. */
function safeClose(target) {
	try {
		target?.close();
	} catch {
		// Closing a failed or half-initialized query must not take down other live sessions.
	}
}

/**
 * Serves sessions on `input` and `output`. `query` is the Agent SDK's; a test passes a stand-in.
 */
export function serve({ input, output, query = sdkQuery }) {
	const sessions = new Map();
	const waiting = new Map();
	let nextId = 1;
	const write = (message) => output.write(`${JSON.stringify(message)}\n`);

	/** Sends the server a question and waits for its answer. An abort answers with `aborted`. */
	function ask(message, signal, aborted) {
		if (signal?.aborted) return Promise.resolve(aborted);
		const id = String(nextId++);
		write({ ...message, id });
		return new Promise((resolve) => {
			const onAbort = () => {
				waiting.delete(id);
				resolve(aborted);
			};
			waiting.set(id, (reply) => {
				signal?.removeEventListener("abort", onAbort);
				resolve(reply);
			});
			signal?.addEventListener("abort", onAbort, { once: true });
		});
	}

	function toolServer(session, tools) {
		const server = new McpServer({ name: TOOL_SERVER, version: "1.0.0" }, { capabilities: { tools: {} } });
		// Raw handlers take the server's JSON Schemas as they are; alwaysLoad keeps the tools out of
		// Claude Code's tool search, so each is there from the first call.
		server.server.setRequestHandler(ListToolsRequestSchema, async () => ({
			tools: tools.map(({ name, description, inputSchema }) => ({ name, description, inputSchema, _meta: { "anthropic/alwaysLoad": true } })),
		}));
		server.server.setRequestHandler(CallToolRequestSchema, async (request, extra) => {
			const toolUseId = request.params._meta?.["claudecode/toolUseId"] ?? null;
			// A call aborted before the server answers returns a readable error to Claude Code.
			const reply = await ask(
				{ type: "tool_call", session: session.key, toolUseId, name: request.params.name, args: request.params.arguments ?? {} },
				extra?.signal,
				{ content: [{ type: "text", text: "Stopped by the learner before this finished." }], isError: true },
			);
			if (reply.endTurn && toolUseId) session.endAfter.add(toolUseId);
			return { content: reply.content, isError: reply.isError };
		});
		return { type: "sdk", name: TOOL_SERVER, instance: server };
	}

	async function open(message) {
		const { session: key, cwd, readDirs, model, effort, resume, persist, systemPrompt, tools, useOwnTools = false, builtinTools } = message;
		const allowOwn = Boolean(useOwnTools) && !isIsolatedEnv();
		// MCP-only jobs do not use Claude Code's built-in tools or coding-assistant preset prompt.
		const mcpOnly = !allowOwn && Array.isArray(builtinTools) && builtinTools.length === 0;
		const session = { key, queue: inputQueue(), endAfter: new Set(), query: null, closing: false, opened: false };
		const nativeId = resume ?? randomUUID();
		try {
			session.query = query({
				prompt: session.queue,
				options: {
					cwd,
					// The learner's files: read there without asking, as in cwd.
					additionalDirectories: readDirs,
					model: model ?? undefined,
					effort: effort ?? undefined,
					...(resume ? { resume } : { sessionId: nativeId }),
					persistSession: persist,
					systemPrompt: mcpOnly ? systemPrompt : { type: "preset", preset: "claude_code", append: systemPrompt },
					mcpServers: { [TOOL_SERVER]: toolServer(session, tools) },
					includePartialMessages: true,
					permissionMode: "default",
					canUseTool: async (tool, toolInput, { signal, toolUseID, mcpServer }) => {
						// godspeed's own tools and the agent's own web search run without asking. The SDK
						// says which server a tool is from; a configured server could reuse the name, never
						// the source.
						if ((mcpServer?.source === "sdk" && mcpServer.name === TOOL_SERVER) || (!mcpServer && tool === WEB_SEARCH_TOOL)) return { behavior: "allow", updatedInput: toolInput };
						// A detached command would report after the turn has ended, where nothing shows it.
						if (!mcpServer && tool === "Bash" && toolInput?.run_in_background === true) {
							return { behavior: "deny", message: "Run this command in the foreground." };
						}
						const reply = await ask({ type: "approval", session: key, tool, input: toolInput, toolUseId: toolUseID ?? null }, signal, { allow: false, message: "Stopped." });
						return reply.allow ? { behavior: "allow", updatedInput: toolInput } : { behavior: "deny", message: reply.message };
					},
					hooks: {
						// A question for the learner ends the turn right after its result.
						PostToolUse: [{ hooks: [async (hook) => (session.endAfter.delete(hook.tool_use_id) ? { continue: false, stopReason: "godspeed is waiting for the learner." } : {})] }],
					},
					...buildAgentOptions(message, key),
				},
			});
		} catch (err) {
			return write({ type: "error", session: key, message: errorText(err) });
		}
		sessions.set(key, session);
		try {
			await session.query.initializationResult?.();
		} catch (err) {
			if (session.closing) return;
			if (sessions.get(key) === session) sessions.delete(key);
			session.queue.end();
			safeClose(session.query);
			return write({ type: "error", session: key, message: errorText(err) });
		}
		if (session.closing) return;
		session.opened = true;
		write({ type: "opened", session: key, nativeId });
		void pump(session);
	}

	/**
	 * Answers with the models Claude Code offers. It starts Claude Code with no input, so no model
	 * is called, and none of the learner's own settings.
	 */
	async function models(message) {
		const { id } = message;
		const queue = inputQueue();
		try {
			const listing = query({
				prompt: queue,
				options: { cwd: tmpdir(), persistSession: false, ...buildAgentOptions({ claudePath: message.claudePath, launcher: message.launcher, useOwnTools: false, builtinTools: [] }, "models") },
			});
			try {
				write({ type: "models", id, models: await listing.supportedModels() });
			} finally {
				queue.end();
				safeClose(listing);
			}
		} catch (err) {
			write({ type: "models", id, error: errorText(err) });
		}
	}

	async function pump(session) {
		try {
			for await (const message of session.query) write({ type: "sdk", session: session.key, message });
		} catch (err) {
			if (!session.closing) write({ type: "error", session: session.key, message: errorText(err) });
		}
		if (sessions.get(session.key) === session) sessions.delete(session.key);
		write({ type: "closed", session: session.key });
	}

	/** Runs a query control call, writing `failure` with the reason when Claude Code refuses it. */
	function control(session, failure, call) {
		call(session.query).catch((err) => write({ ...failure, session: session.key, message: errorText(err) }));
	}

	function take(message) {
		const session = sessions.get(message.session);
		switch (message.type) {
			case "open":
				return void open(message);
			case "models":
				return void models(message);
			case "tool_result":
			case "approval": {
				const resolve = waiting.get(message.id);
				waiting.delete(message.id);
				return resolve?.(message);
			}
		}
		if (!session) return write({ type: "error", session: message.session ?? null, message: `no open session ${message.session}` });
		switch (message.type) {
			case "send":
				return session.queue.push({ type: "user", message: { role: "user", content: message.content }, parent_tool_use_id: null, session_id: "" });
			case "interrupt":
				return control(session, { type: "error" }, (query) => query.interrupt());
			// A refused model or effort is no `error`, which ends the turn: Claude Code goes on with
			// the reply it is writing.
			case "model":
				return control(session, { type: "refused", change: "model" }, (query) => query.setModel(message.model));
			case "effort":
				// Null goes back to the model's own default effort.
				return control(session, { type: "refused", change: "effort" }, (query) => query.applyFlagSettings({ effortLevel: message.effort }));
			case "close":
				session.closing = true;
				session.queue.end();
				safeClose(session.query);
				if (!session.opened) {
					if (sessions.get(session.key) === session) sessions.delete(session.key);
					write({ type: "closed", session: session.key });
				}
				return;
			default:
				return write({ type: "error", session: session.key, message: `unknown message type ${message.type}` });
		}
	}

	const lines = createInterface({ input });
	lines.on("line", (line) => {
		if (!line.trim()) return;
		let message;
		try {
			message = JSON.parse(line);
		} catch {
			return write({ type: "error", session: null, message: `a line that is not JSON: ${line.slice(0, 200)}` });
		}
		take(message);
	});
	return lines;
}

// Run as a program, not imported by a test. Node names its main module by its real path.
if (process.argv[1] && import.meta.url === pathToFileURL(realpathSync(process.argv[1])).href) {
	const lines = serve({ input: process.stdin, output: process.stdout });
	// The server closing stdin ends every session's Claude Code with the helper.
	lines.on("close", () => process.exit(0));
}
