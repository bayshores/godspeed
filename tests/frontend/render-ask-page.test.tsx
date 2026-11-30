/**
 * The Ask page: the chats card beside the chat, the address that names the chat, a first send that
 * makes a chat and moves the address to it, and the words kept in each chat's box. The chat's own
 * screens are in render-talk-chat.test.tsx.
 */
import React, { act } from "react";
(globalThis as Record<string, unknown>).React = React;

import assert from "node:assert/strict";
import { afterEach, beforeEach, describe, it } from "node:test";
import { createRoot, type Root } from "react-dom/client";
import { MemoryRouter, Route, Routes, useLocation } from "react-router";
import { parseHTML } from "linkedom";
import { mathBoxView, stubCodeMirrorDom } from "../math-box-dom.ts";
import { teacherApi } from "../teacher-api.ts";
import type { TalkChat } from "../../src/shared/core/index.ts";

const dom = parseHTML("<html><body></body></html>");
stubCodeMirrorDom(dom);
const store = new Map<string, string>();
Object.assign(globalThis, {
	window: dom.window,
	document: dom.document,
	Element: dom.window.Element,
	HTMLElement: dom.window.HTMLElement,
	Node: dom.window.Node,
	CustomEvent: dom.window.CustomEvent,
	IS_REACT_ACT_ENVIRONMENT: true,
	self: globalThis,
	ResizeObserver: class {
		observe() {}
		disconnect() {}
	},
	// The thread measures its scrolling room; linkedom has no layout.
	getComputedStyle: () => ({ paddingTop: "0", paddingBottom: "0" }),
	localStorage: { getItem: (k: string) => store.get(k) ?? null, setItem: (k: string, v: string) => store.set(k, v), removeItem: (k: string) => store.delete(k) },
});
(dom.window.Element.prototype as unknown as { scrollIntoView: () => void }).scrollIntoView = () => {};
(dom.window.Element.prototype as unknown as { scrollTo: () => void }).scrollTo = () => {};

const { AskPage } = await import("../../src/frontend/components/ask/ask-page.tsx");
const { TeacherContext } = await import("../../src/frontend/components/teacher/teacher-context.ts");
const { ServerEventsProvider } = await import("../../src/frontend/components/server-events.tsx");
const { AgentFolderProvider } = await import("../../src/frontend/components/agent-folder/agent-folder-context.tsx");
const { AgentSetupProvider } = await import("../../src/frontend/components/agent-setup/agent-setup-context.tsx");
import type { TeacherApi } from "../../src/frontend/components/teacher/teacher-context.ts";

const noEvents = () => ({ onEvent() {}, onOpen() {}, close() {} });
const passed = (check: string, fact: string | null = null) => ({ check, state: "passed", fact, problem: null, reason: null, needs: null, link: null });
const READY = { agent: "claude", checking: false, ownCommand: false, checks: [passed("installed", "2.1.340"), passed("node", "22.1.0"), passed("upToDate"), passed("loggedIn", "Max plan")], failing: null, login: null, update: null };
const readChat = {
	messages: [
		{ id: "m1", role: "user", content: "What is a limit?", timestamp: 1 },
		{ id: "m2", role: "assistant", content: [{ type: "text", text: "A limit is where a function heads." }], api: "faux", provider: "faux", model: "faux", usage: {}, stopReason: "stop", timestamp: 2 },
	],
	turnInFlight: false,
	earlier: [],
};

const realFetch = globalThis.fetch;
let posted: { url: string; body: Record<string, unknown> | null }[] = [];
beforeEach(() => {
	posted = [];
	globalThis.fetch = (async (url: string, init?: RequestInit) => {
		if (init?.method === "POST") posted.push({ url, body: init.body ? JSON.parse(String(init.body)) : null });
		if (url === "/api/agent/models") return Response.json({ agent: "claude", models: [{ id: "sonnet", name: "Sonnet 5.5", default: true }] });
		if (url === "/api/agent/health") return Response.json(READY);
		if (url === "/api/agent-folder") return Response.json({ folder: "/home/ada/godspeed", short: "~/godspeed", exists: true, startCommands: {}, oldSetup: { plugin: false, codex: false }, agent: "claude", model: {} });
		if (url === "/api/chats" && init?.method === "POST") return Response.json({ id: "chat_new" });
		if (/^\/api\/chats\/chat_/.test(url)) return Response.json(readChat);
		return Response.json({});
	}) as typeof fetch;
});

let host: HTMLElement | null = null;
let root: Root | null = null;
afterEach(async () => {
	await act(async () => root?.unmount());
	host?.remove();
	host = root = null;
	globalThis.fetch = realFetch;
	store.clear();
});

const settle = () => act(() => new Promise((r) => setTimeout(r, 20)));
const q = (testid: string) => document.querySelector<HTMLElement>(`[data-testid="${testid}"]`);
const all = (testid: string) => [...document.querySelectorAll<HTMLElement>(`[data-testid="${testid}"]`)];
const click = async (el: Element | null) => {
	assert.ok(el, "the key shows");
	await act(async () => (el as HTMLElement).click());
	await settle();
};

const row = (id: string, title: string, over: Partial<TalkChat> = {}): TalkChat => ({ id, title, updatedAt: new Date().toISOString(), agent: "claude", model: null, running: false, answered: true, ...over });
const CHATS = [row("chat_1", "Limits proof"), row("chat_2", "Counting")];

function Path() {
	return <span data-testid="path">{useLocation().pathname}</span>;
}

/** The Ask page at `path`, with the teacher's chats. */
async function ask(path: string, teacher: Partial<TeacherApi> = {}) {
	host = document.createElement("div");
	document.body.appendChild(host);
	root = createRoot(host);
	await act(async () =>
		root!.render(
			<MemoryRouter initialEntries={[path]}>
				<ServerEventsProvider connect={noEvents as never}>
					<TeacherContext.Provider value={teacherApi({ chats: CHATS, canAsk: true, ...teacher })}>
						<AgentFolderProvider>
							<AgentSetupProvider>
								<Path />
								<Routes>
									<Route path="ask/:id?" element={<AskPage />} />
								</Routes>
							</AgentSetupProvider>
						</AgentFolderProvider>
					</TeacherContext.Provider>
				</ServerEventsProvider>
			</MemoryRouter>,
		),
	);
	await settle();
}

describe("a new chat", () => {
	it("shows the chats card, Try asking and the box", async () => {
		await ask("/ask");
		assert.ok(q("ask-page"));
		assert.equal(q("ask-chats")?.querySelector("h2")?.textContent, "Chats");
		assert.equal(q("talk-try")?.querySelector("h2")?.textContent, "Try asking");
		assert.ok(q("talk-writing"));
		assert.deepEqual(all("ask-chat").map((el) => el.textContent?.replace(/\d.*$/, "").replace(/now$/, "").trim()), ["Limits proof", "Counting"]);
		assert.equal(q("ask-chat-open"), null, "no chat is open");
		assert.equal(q("ask-new")?.getAttribute("aria-current"), "page", "New chat is where the window is");
		assert.equal(q("ask-back"), null, "the chats are already in view");
	});

	it("the first send makes the chat, and the address becomes the chat's", async () => {
		await ask("/ask");
		await click(all("talk-starter")[1]!);
		assert.deepEqual(
			posted.map((p) => [p.url, p.body]),
			[
				["/api/chats", { kind: "talk", text: "Teach me a new topic" }],
				["/api/chat", { chatId: "chat_new", input: { type: "text", text: "Teach me a new topic" } }],
			],
			"the chat is made, then its first message is sent",
		);
		assert.equal(q("path")?.textContent, "/ask/chat_new");
		assert.ok(q("teacher-thread"), "the chat is shown");
		assert.equal(q("talk-try"), null);
		assert.ok(q("ask-back"), "a chat has a key back to the chats in a narrow window");
	});

	it("says where the chats are kept while there are none", async () => {
		await ask("/ask", { chats: [] });
		assert.equal(q("ask-chats")?.textContent?.includes("Your chats with Ada are kept here."), true);
		assert.equal(all("ask-chat").length, 0);
	});
});

describe("a chat", () => {
	it("is shown by its address, and its row in the card is marked", async () => {
		await ask("/ask/chat_2");
		assert.ok(q("teacher-thread"), "its thread");
		assert.equal(q("talk-try"), null, "no Try asking in a chat that was used");
		const open = q("ask-chat-open");
		assert.match(open?.textContent ?? "", /^Counting/);
		assert.equal(open?.getAttribute("aria-current"), "page");
		assert.deepEqual(all("ask-chat").map((el) => el.textContent?.startsWith("Limits proof")), [true]);
		assert.equal(q("ask-new")?.getAttribute("aria-current"), null);
	});

	it("a row opens its chat, and New chat opens a new one; Chats leads back from a chat", async () => {
		await ask("/ask/chat_1");
		await click(q("ask-chat"));
		assert.equal(q("path")?.textContent, "/ask/chat_2");
		assert.match(q("ask-chat-open")?.textContent ?? "", /^Counting/);
		await click(q("ask-back"));
		assert.equal(q("path")?.textContent, "/ask");
		assert.ok(q("talk-try"));
		await click(q("ask-chat"));
		await click(q("ask-new"));
		assert.equal(q("path")?.textContent, "/ask");
	});

	it("an id that needs encoding names its chat", async () => {
		await ask("/ask/chat%201", { chats: [row("chat 1", "Spaced out")] });
		assert.match(q("ask-chat-open")?.textContent ?? "", /^Spaced out/);
	});

	it("the words typed in one chat are not in another's box", async () => {
		await ask("/ask/chat_1");
		const box = await mathBoxView(document.body);
		await act(async () => box.dispatch({ changes: { from: 0, to: box.state.doc.length, insert: "half a thought" } }));
		await click(q("ask-chat"));
		assert.equal(q("path")?.textContent, "/ask/chat_2");
		const other = await mathBoxView(document.body);
		assert.equal(other.state.doc.toString(), "");
		await click(all("ask-chat")[0]!);
		const back = await mathBoxView(document.body);
		assert.equal(back.state.doc.toString(), "half a thought", "kept for the chat it was written in");
		await act(async () => back.dispatch({ changes: { from: 0, to: back.state.doc.length, insert: "" } }));
	});
});

describe("the chats card", () => {
	it("says which chat the teacher works in and which waits for the learner", async () => {
		const chats = [row("chat_1", "Limits proof", { running: true }), row("chat_2", "Counting", { running: true }), row("chat_3", "Sorting")];
		await ask("/ask", { chats, waiting: { lessons: [], talk: ["chat_2"] } });
		const [working, waits, rests] = all("ask-chat").map((el) => el.textContent ?? "");
		assert.match(working!, /working$/);
		assert.match(waits!, /needs you$/, "waiting beats working");
		assert.doesNotMatch(rests!, /working|needs you/);
	});

	it("names an agent only when both agents have chats", async () => {
		await ask("/ask");
		assert.doesNotMatch(q("ask-chats")?.textContent ?? "", /Claude Code|Codex/);
		await act(async () => root!.unmount());
		host!.remove();
		await ask("/ask", { chats: [row("chat_1", "Limits proof"), row("chat_2", "Sorting", { agent: "codex" })] });
		const text = all("ask-chat").map((el) => el.textContent ?? "");
		assert.match(text[0]!, /Limits proof, Claude Code/);
		assert.match(text[1]!, /Sorting, Codex/);
	});

	it("shows New chat alone before the first read of the chats", async () => {
		await ask("/ask", { chats: null });
		assert.ok(q("ask-new"));
		assert.equal(all("ask-chat").length, 0);
		assert.equal(q("ask-chats")?.textContent?.includes("are kept here"), false);
	});
});

describe("resuming today's Ask chat", () => {
	it("opens today's newest chat when arriving from another page, unless a draft is typed or none is from today", async () => {
		const { ASK_RESUME_STATE, todayAskChat } = await import("../../src/frontend/components/teacher/ask-place.ts");
		const now = Date.now();
		const todayIso = new Date(now).toISOString();
		const oldIso = new Date(now - 3 * 86_400_000).toISOString();
		assert.equal(todayAskChat([{ id: "old", updatedAt: oldIso }, { id: "now", updatedAt: todayIso }], now), "now");
		assert.equal(todayAskChat([{ id: "old", updatedAt: oldIso }], now), null);

		// Arriving with ASK_RESUME_STATE replaces /ask with today's chat.
		await ask({ pathname: "/ask", state: ASK_RESUME_STATE } as never, {
			chats: [row("old", "Old chat", { updatedAt: oldIso }), row("today", "Today's chat", { updatedAt: todayIso })],
		});
		assert.equal(q("path")?.textContent, "/ask/today");
	});
});
