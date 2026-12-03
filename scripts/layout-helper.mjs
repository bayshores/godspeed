/**
 * layout-helper.mjs — the stand-in for godspeed's Claude helper that `npm run layout` and the gpui
 * app's `--self-test` start instead (LH_CLAUDE_HELPER, a debug build only). It speaks the helper's JSON lines
 * (crates/runtime/src/claude/protocol.rs) and plays the made-up lessons of layout-lessons.mjs
 * through godspeed's real lesson tools, so no agent runs and every word is fixed.
 *
 * A session's first message says which lesson it is; each message after it is the next turn of
 * that lesson. A turn plays the lesson's next replies: its text, then its tool calls one at a
 * time, each waiting for godspeed's answer. The turn ends when a tool ends it (a question for the
 * learner), when a reply calls no tool, or when the lesson has no reply left. Which reply each
 * lesson is at is kept in LAYOUT_HELPER_DIR, since the app is started twice and resumes its
 * sessions. A lesson that holds never ends its turn until it is stopped, and so does a turn the
 * printed homework's line (PRINTED_HOLDS) starts; the word a screen writes
 * to the `desk` file in that folder makes it read files as an agent at work would (`read`), ask
 * to run a command (`approve`), write a reply's first sentence and go back to reading under it
 * (`stream`), or write its last sentence and end the turn (`finish`).
 *
 * While the stand-in agent is signed out (the state file LAYOUT_AGENT_STATE names, layout.mjs), a
 * lesson's turn fails at once, as Claude Code's does when it isn't logged in.
 *
 * A session that is not kept is one of godspeed's background jobs: its one turn plays the fixed
 * answer layout-jobs.mjs gives for the job's tools and request.
 *
 * A session opened with the Ask page's prompt is one of its chats: a message that
 * asks for the slope checker holds its turn like a holding lesson (the desk's screens); one that
 * asks to update Lab Algebra is the teacher's round of work that Follow's slip shows (it reads the
 * space, searches the web and holds, and the desk file's `change` adds a homework in that round,
 * `done` takes it away and ends the turn); one the seed sends (SEED_CALL) calls the tool it names
 * and replies with the tool's answer as base64url JSON; one that asks to prepare for something
 * dated (TALK_ASKS_DATE) calls ask_deadline_date and asks for the date; any other is answered at
 * once with TALK_REPLY.
 */
import * as fs from "node:fs";
import * as path from "node:path";
import { randomUUID } from "node:crypto";
import { createInterface } from "node:readline";
import { inDays, jobAnswer, PASSAGE, sleep } from "./layout-jobs.mjs";
import { LESSONS, PLAN_ORDER_SENT_BACK, PRINTED_HOLDS, SEED_CALL, TALK_ASKS_DATE, TALK_HOLDS, TALK_ROUND } from "./layout-lessons.mjs";

const DIR = process.env.LAYOUT_HELPER_DIR;
const STATE = DIR && path.join(DIR, "state.json");
const DESK = DIR && path.join(DIR, "desk");
const AGENT_STATE = process.env.LAYOUT_AGENT_STATE;
/** The passage the seed found, which lessons cite. */
const CITED = DIR && path.join(DIR, "passage");

/** Where each session's lesson stands: native id -> { lesson (an index of LESSONS), next reply }. */
const stands = STATE && fs.existsSync(STATE) ? JSON.parse(fs.readFileSync(STATE, "utf8")) : {};
const save = () => STATE && fs.writeFileSync(STATE, JSON.stringify(stands));

const write = (message) => process.stdout.write(`${JSON.stringify(message)}\n`);
const log = (line) => process.stderr.write(`[layout helper] ${line}\n`);
const sdk = (session, message) => write({ type: "sdk", session, message: { ...message, parent_tool_use_id: null } });
const textDelta = (session, word) => sdk(session.key, { type: "stream_event", event: { type: "content_block_delta", delta: { type: "text_delta", text: word } } });

/** Words only the Ask page's prompt holds, which mark a session as one of its chats. */
const TALK_KEY = "godspeed's Ask page";
const TALK_REPLY =
	"One thing this week: **Pop quiz: graphing**, Friday at 10:00 AM. You haven't tested either of its two topics yet, so start with *slope from a graph* tonight and *intercepts of a line* tomorrow.\n\nAfter that comes **Homework 3: graphing lines** on December 4.";
const DATE_QUESTION = "Your files put the spring final in the last week of classes. Which day and time is yours?";

const sessions = new Map();
/** Calls waiting for godspeed's answer, by id. */
const waiting = new Map();
let nextId = 1;

/** `value` with {passage} filled in wherever a string holds it. */
function filled(value, passage) {
	if (typeof value === "string") return value.replaceAll("{passage}", passage ?? "");
	if (Array.isArray(value)) return value.map((item) => filled(item, passage));
	if (value && typeof value === "object") return Object.fromEntries(Object.entries(value).map(([key, item]) => [key, filled(item, passage)]));
	return value;
}

/** A tool call with the id godspeed will know it by. */
const newCall = (name, args) => ({ id: String(nextId++), name, arguments: args });

/** Sends one call and waits for godspeed's answer; a stop answers `stopped`. */
function callTool(session, call) {
	write({ type: "tool_call", id: call.id, session: session.key, toolUseId: `toolu_${call.id}`, name: call.name, args: call.arguments });
	return new Promise((done) => {
		waiting.set(call.id, (answer) => {
			session.cancel = null;
			done(answer);
		});
		session.cancel = () => {
			waiting.delete(call.id);
			session.cancel = null;
			done({ stopped: true });
		};
	});
}

/** Sends the assistant message of one step: text, then the tool uses that follow it. */
function assistant(session, text, calls) {
	if (text) {
		for (const word of text.split(/(?<= )/)) textDelta(session, word);
	}
	const content = [...(text ? [{ type: "text", text }] : []), ...calls.map((call) => ({ type: "tool_use", id: `toolu_${call.id}`, name: `mcp__godspeed__${call.name}`, input: call.arguments }))];
	if (content.length > 0) sdk(session.key, { type: "assistant", message: { content } });
}

/** One of the agent's own tools, started and done. */
function ownTool(session, name, input) {
	const id = `toolu_own_${nextId++}`;
	sdk(session.key, { type: "assistant", message: { content: [{ type: "tool_use", id, name, input }] } });
	sdk(session.key, { type: "user", message: { content: [{ type: "tool_result", tool_use_id: id }] } });
}

const textOf = (answer) => (answer.content ?? []).map((part) => part.text ?? "").join("\n");

/** Plays one reply. Answers "ended" when a tool ended the turn, "stopped" when the turn was stopped,
 *  "went on" when the turn goes on to the next reply, and "done" when it ends with this one. */
async function playReply(session, reply) {
	const calls = (reply.tool_calls ?? []).map((call) => newCall(call.name, filled(call.arguments, session.passage)));
	assistant(session, filled(reply.text ?? "", session.passage), calls);
	if (calls.length === 0) return "done";
	for (const call of calls) {
		let answer = await callTool(session, call);
		// A card tagged past a plan step the lesson never asked comes back once; the same card sent
		// again goes through.
		if (!answer.stopped && textOf(answer).includes(PLAN_ORDER_SENT_BACK)) {
			const again = newCall(call.name, call.arguments);
			assistant(session, "", [again]);
			answer = await callTool(session, again);
		}
		if (answer.stopped) return "stopped";
		if (answer.endTurn) return "ended";
	}
	return "went on";
}

/** Searches the space's files (the chat's own when `spaceId` is left out) and reads the first passage found. */
async function readPassage(session, spaceId) {
	const scope = spaceId === undefined ? {} : { space_id: spaceId };
	const found = await callTool(session, newCall("search_space_files", { ...scope, query: "graphing" }));
	const passage = found.stopped ? null : PASSAGE.exec(textOf(found))?.[0];
	if (passage) await callTool(session, newCall("read_passage", { ...scope, passage_id: passage }));
}

/** Reads a file of its own, then a passage of the space's, as an agent at work would. */
async function readFiles(session) {
	ownTool(session, "Read", { file_path: "notes.md" });
	await readPassage(session);
}

/** Asks to run a command, and leaves the card on the desk until the learner answers it. */
function askApproval(session) {
	if (session.approval && waiting.has(session.approval)) return;
	const id = `approval_${nextId++}`;
	const toolUseId = `toolu_own_${nextId++}`;
	const input = { command: "ls notes" };
	session.approval = id;
	sdk(session.key, { type: "assistant", message: { content: [{ type: "tool_use", id: toolUseId, name: "Bash", input }] } });
	waiting.set(id, (answer) => {
		if (answer.allow) sdk(session.key, { type: "user", message: { content: [{ type: "tool_result", tool_use_id: toolUseId }] } });
	});
	write({ type: "approval", id, session: session.key, tool: "Bash", input, toolUseId });
}

const FIRST_SENTENCE = "To solve an equation, undo what was done to x in the opposite order.";

const LAST_SENTENCE = "In 2x + 3 = 11, take 3 from both sides, then halve both, so x = 4.";

/** Writes `text` word by word, as the agent streams its words. */
async function writeWords(session, text) {
	for (const word of text.split(/(?<= )/)) {
		textDelta(session, word);
		await sleep(60);
	}
	sdk(session.key, { type: "assistant", message: { content: [{ type: "text", text }] } });
}

/** Writes a reply's first sentence word by word, once, then reads a file of its own: a step after
 *  the words, so the page shows a reply half written with the desk's steps still there. */
async function writeThenRead(session) {
	if (session.wrote) return;
	session.wrote = true;
	await writeWords(session, FIRST_SENTENCE);
	ownTool(session, "Read", { file_path: "notes.md" });
}

/** Writes the reply's last sentence, once, and ends the turn with it: the reply is finished. */
async function finishReply(session) {
	if (session.finished) return;
	await writeWords(session, LAST_SENTENCE);
	session.finished = true;
}

/** The space the round reads, the homework it adds, and its last words. */
const ROUND_SPACE = "Lab Algebra";
const ROUND_HOMEWORK = "Homework 7: slopes";
const ROUND_REPLY = "Lab Algebra is up to date.";
const answerOf = (answer) => (answer.stopped ? {} : JSON.parse(textOf(answer) || "{}"));

/** Adds a homework to the space in the round, and reads the space for its id. */
async function addHomework(session) {
	await callTool(session, newCall("add_space_deadline", { space_id: session.space, deadlines: [{ kind: "homework", name: ROUND_HOMEWORK, date: inDays(6) }] }));
	const read = await callTool(session, newCall("read_space", { space_id: session.space }));
	session.homework = answerOf(read).deadlines?.find((deadline) => deadline.name === ROUND_HOMEWORK)?.id ?? "";
}

/** Takes the homework away again, and lets the round's turn end. */
async function endRound(session) {
	if (session.homework) await callTool(session, newCall("remove_space_deadline", { space_id: session.space, deadline_id: session.homework }));
	session.homework = "";
	session.finished = true;
}

/** Asks to approve a workspace update plan via `propose_plan`, leaving the plan card on the desk. */
function askPlan(session) {
	if (session.planAsked) return;
	session.planAsked = true;
	const call = newCall("propose_plan", {
		title: "Update Lab Algebra",
		summary: "Update Lab Algebra from your new files",
		weight: "medium",
		scope: "2 deadlines, 1 file (~8k tokens)",
		items: [
			{ id: "d1", label: "Add Homework 7: slopes (due next week)", detail: "Matches your weekly homework rhythm" },
			{ id: "f1", label: "Link Graphing quiz prep.md to Pop quiz: graphing" },
		],
	});
	assistant(session, "", [call]);
	void callTool(session, call);
}

/** The requests a screen can make of a held turn, by the word it writes to the desk file. */
const DESK_REQUESTS = { read: readFiles, approve: askApproval, plan: askPlan, stream: writeThenRead, finish: finishReply, change: addHomework, done: endRound };

/** Holds the turn until it is stopped or a request ends it, doing what the desk file asks while it waits. */
async function hold(session) {
	while (!session.stopped && !session.finished) {
		if (DESK && fs.existsSync(DESK)) {
			await DESK_REQUESTS[fs.readFileSync(DESK, "utf8").trim()]?.(session);
			fs.rmSync(DESK, { force: true });
		}
		await sleep(100);
	}
}

function finish(session, stopped) {
	if (session.closed) return;
	sdk(session.key, stopped ? { type: "result", subtype: "error_during_execution", is_error: true, errors: [] } : { type: "result", subtype: "success", is_error: false });
}

/** The passage the seed found, or null before it has written it. */
const readCited = () => (CITED && fs.existsSync(CITED) ? fs.readFileSync(CITED, "utf8").trim() : null);

/** The passage the seed found. A job can start before the seed has written it, so it waits. */
async function citedPassage(session) {
	for (let tries = 0; CITED && !fs.existsSync(CITED) && tries < 600 && !session.stopped; tries++) await sleep(100);
	return readCited();
}

/** One model call's tokens, as Claude Code streams them, so the job's run keeps what it took
 *  (Activity's graph costs read it). */
function modelCall(session) {
	sdk(session.key, { type: "stream_event", event: { type: "message_start", message: { usage: { input_tokens: 1200, cache_creation_input_tokens: 0, cache_read_input_tokens: 0 } } } });
	sdk(session.key, { type: "stream_event", event: { type: "message_delta", usage: { output_tokens: 300 } } });
}

/** A job's turn: its answer, once. A follow-up turn, or a job no answer fits, ends with no reply. */
async function playJob(session, texts) {
	session.passage = await citedPassage(session);
	const answer = session.answered ? null : jobAnswer({ tools: session.job.tools, text: texts.join("\n"), cwd: session.job.cwd }, session.passage);
	if (!session.answered && !answer) log(`no job answer for ${JSON.stringify(texts.join("\n").slice(0, 80))}`);
	session.answered = true;
	if (answer?.holds) {
		while (!session.stopped) await sleep(100);
		return finish(session, true);
	}
	if (answer) modelCall(session);
	const how = answer ? await playReply(session, answer) : "done";
	return finish(session, how === "stopped");
}

/** The teacher's round in an Ask page chat: it reads the space as an agent would (four steps) and
 *  searches the web, then holds until a screen's `done`. */
async function playRound(session) {
	const spaces = await callTool(session, newCall("list_spaces", {}));
	session.space = answerOf(spaces).spaces?.find((space) => space.name === ROUND_SPACE)?.id ?? "";
	await callTool(session, newCall("read_space", { space_id: session.space }));
	await readPassage(session, session.space);
	ownTool(session, "WebSearch", { query: "lab algebra homework 7" });
	await hold(session);
	if (session.stopped) return finish(session, true);
	assistant(session, ROUND_REPLY, []);
	return finish(session, false);
}

/** One of the seed's tool calls: the tool's answer goes back as the reply, `{ isError, texts }` in
 *  base64url, so the chat keeps it word for word. */
async function playSeedCall(session, { name, arguments: args }) {
	const call = newCall(name, args);
	assistant(session, "", [call]);
	const answer = await callTool(session, call);
	if (answer.stopped) return finish(session, true);
	const texts = (answer.content ?? []).filter((part) => part.type === "text").map((part) => part.text);
	assistant(session, Buffer.from(JSON.stringify({ isError: !!answer.isError, texts })).toString("base64url"), []);
	return finish(session, false);
}

/** The teacher asks for a date before preparing: the tool that draws the Skip key, then its
 *  question as the reply's last words. */
async function playDateQuestion(session) {
	const call = newCall("ask_deadline_date", { name: "Spring final" });
	assistant(session, "", [call]);
	const answer = await callTool(session, call);
	if (answer.stopped) return finish(session, true);
	assistant(session, DATE_QUESTION, []);
	return finish(session, false);
}

/** An Ask page chat's turn: one of the seed's tool calls, held while the learner asks for the slope
 *  checker, the teacher's round when they ask to update Lab Algebra, its question about a date, else
 *  one fixed reply. */
async function playTalk(session, texts) {
	const seed = texts.find((text) => text.startsWith(SEED_CALL));
	if (seed) return playSeedCall(session, JSON.parse(seed.slice(SEED_CALL.length)));
	if (texts.some((text) => text.includes(TALK_HOLDS))) {
		await hold(session);
		return finish(session, true);
	}
	if (texts.some((text) => text.includes(TALK_ROUND))) return playRound(session);
	if (texts.some((text) => text.includes(TALK_ASKS_DATE))) return playDateQuestion(session);
	assistant(session, TALK_REPLY, []);
	return finish(session, false);
}

/** The turn a message starts: the lesson's next replies. */
async function playTurn(session, texts) {
	session.stopped = false;
	session.finished = false;
	sdk(session.key, { type: "system", subtype: "init" });
	if (session.job) return playJob(session, texts);
	if (session.talk) return playTalk(session, texts);
	if (AGENT_STATE && fs.existsSync(AGENT_STATE) && fs.readFileSync(AGENT_STATE, "utf8").trim() === "signed-out") {
		return sdk(session.key, { type: "result", subtype: "success", is_error: true, result: "Not logged in · Please run /login" });
	}
	// The printed homework's line holds its turn by its words, whichever session it comes in.
	if (texts.some((text) => text.includes(PRINTED_HOLDS))) {
		await hold(session);
		return finish(session, !session.finished);
	}
	session.passage = readCited();
	if (!session.lesson) {
		const at = LESSONS.findIndex((lesson) => lesson.is(texts));
		if (at < 0) log(`no lesson starts with ${JSON.stringify(texts.map((text) => text.slice(0, 60)))}`);
		else session.lesson = { at, next: 0 };
	}
	const lesson = session.lesson && LESSONS[session.lesson.at];
	if (lesson?.holds) {
		await hold(session);
		return finish(session, !session.finished);
	}
	for (;;) {
		const reply = lesson?.replies[session.lesson.next];
		if (!reply) return finish(session, false);
		stands[session.native] = { ...session.lesson, next: ++session.lesson.next };
		save();
		const how = await playReply(session, reply);
		if (how === "stopped") return finish(session, true);
		if (how !== "went on") return finish(session, false);
	}
}

function open(message) {
	const { session: key, resume } = message;
	const native = resume ?? randomUUID();
	const job = message.persist === false ? { tools: (message.tools ?? []).map((tool) => tool.name), cwd: message.cwd } : null;
	const talk = (message.systemPrompt ?? "").includes(TALK_KEY);
	const session = { key, native, job, talk, lesson: stands[native] ? { ...stands[native] } : null, passage: null, cancel: null, stopped: false, closed: false, turns: Promise.resolve() };
	sessions.set(key, session);
	write({ type: "opened", session: key, nativeId: native });
}

/** The models the stand-in offers, as the Agent SDK's supportedModels() names them. */
const MODELS = [
	{ value: "default", resolvedModel: "claude-opus-5-5", displayName: "Default (recommended)", description: "Opus 5.5 · Best for everyday, complex tasks" },
	{ value: "opus", resolvedModel: "claude-opus-5-5", displayName: "Opus", description: "Opus 5.5 · Most capable for ambitious work" },
	{ value: "haiku", resolvedModel: "claude-haiku-4-5", displayName: "Haiku", description: "Haiku 4.5 · Fastest for quick answers" },
];

function take(message) {
	if (message.type === "open") return open(message);
	if (message.type === "models") return write({ type: "models", id: message.id, models: MODELS });
	if (message.type === "tool_result" || message.type === "approval") {
		const done = waiting.get(message.id);
		waiting.delete(message.id);
		return done?.(message);
	}
	const session = sessions.get(message.session);
	if (!session) return write({ type: "error", session: message.session ?? null, message: `no open session ${message.session}` });
	switch (message.type) {
		case "send": {
			const texts = (message.content ?? []).filter((part) => part.type === "text").map((part) => part.text);
			session.turns = session.turns.then(() => playTurn(session, texts));
			return;
		}
		case "interrupt":
			session.stopped = true;
			return session.cancel?.();
		case "close":
			session.closed = true;
			session.stopped = true;
			session.cancel?.();
			sessions.delete(message.session);
			return write({ type: "closed", session: message.session });
	}
}

const lines = createInterface({ input: process.stdin });
lines.on("line", (line) => {
	if (line.trim()) take(JSON.parse(line));
});
lines.on("close", () => process.exit(0));
