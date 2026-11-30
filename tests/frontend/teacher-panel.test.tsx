/**
 * The teacher's panel as the provider holds it: Activity alone under the head (Follow, never a
 * typing box); what opens and closes it; the line a page key hands the teacher, which makes a new
 * chat; and "You asked", the rows of the Ask page's chats that the teacher works in, waits in or
 * has answered. The chat's own screens are in render-talk-chat.test.tsx and render-ask-page.test.tsx.
 */
import "../window-dom.ts";
import { stubCodeMirrorDom } from "../math-box-dom.ts";
import React, { act } from "react";
(globalThis as Record<string, unknown>).React = React;
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, describe, it } from "node:test";
import assert from "node:assert/strict";
import { dom } from "../window-dom.ts";

const { MemoryRouter, useLocation, useNavigate } = await import("react-router");
const { RestartDialog } = await import("../../src/frontend/components/restart-dialog.tsx");
const { TeacherProvider } = await import("../../src/frontend/components/teacher/teacher-provider.tsx");
const { useTeacher } = await import("../../src/frontend/components/teacher/teacher-context.ts");
const { ServerEventsProvider } = await import("../../src/frontend/components/server-events.tsx");
const { AgentFolderProvider } = await import("../../src/frontend/components/agent-folder/agent-folder-context.tsx");
const { AgentSetupProvider } = await import("../../src/frontend/components/agent-setup/agent-setup-context.tsx");

stubCodeMirrorDom(dom);
// linkedom lays nothing out, and the panel measures the window.
Object.assign(dom.window, { innerWidth: 1400 });
// The provider escapes the names of what it lights.
(globalThis as Record<string, unknown>).CSS = { escape: (name: string) => name };

const FOLDER = { folder: "/home/ada/godspeed", short: "~/godspeed", exists: true, startCommands: {}, oldSetup: { plugin: false, codex: false }, agent: "claude" as string | null, model: {} };
const passed = (check: string) => ({ check, state: "passed", fact: null, problem: null, reason: null, needs: null, link: null });
const READY = { agent: "claude", checking: false, ownCommand: false, checks: ["installed", "node", "upToDate", "loggedIn"].map(passed), failing: null, login: null, update: null };

interface Chat {
	id: string;
	title: string;
	running: boolean;
	answered: boolean;
}
/** A chat whose newest reply ended whole, unless `answered` says it was stopped or failed. */
const chat = (id: string, running = false, answered = true): Chat => ({ id, title: `Chat ${id}`, running, answered });

const realFetch = globalThis.fetch;
/** What the page asked the server for, in order: "POST /api/chats", "POST /api/chat". */
let calls: { url: string; body: Record<string, unknown> }[] = [];
/** The Ask page's chats as the server lists them. */
let talkChats: Chat[] = [];
/** Whether the server takes a new chat and a first message. */
let makeFails = false;
let sendFails = false;
let listeners = new Map<string, (raw: string) => void>();

beforeEach(() => {
	calls = [];
	talkChats = [];
	makeFails = false;
	sendFails = false;
	listeners = new Map();
	let folder = FOLDER;
	globalThis.fetch = (async (url: string, init?: RequestInit) => {
		const body = init?.body ? (JSON.parse(String(init.body)) as Record<string, unknown>) : {};
		if (init?.method === "POST") calls.push({ url, body });
		if (url.startsWith("/api/graph/costs")) return new Response(null, { status: 404 });
		if (url === "/api/agent/health") return Response.json(READY);
		if (url.startsWith("/api/chats?")) return Response.json({ chats: talkChats.map((c) => ({ ...c, updatedAt: "2026-11-27T10:00:00Z" })) });
		if (url === "/api/chats" && init?.method === "POST") return makeFails ? Response.json({ error: "no" }, { status: 500 }) : Response.json({ id: "chat_new" });
		if (url === "/api/chat" && init?.method === "POST") return sendFails ? Response.json({ error: "no" }, { status: 500 }) : Response.json({});
		if (url === "/api/activity/abort") return Response.json({});
		if (init?.method === "PATCH") folder = { ...folder, agent: String(body.agent) };
		return Response.json(folder);
	}) as unknown as typeof fetch;
});
afterEach(() => {
	globalThis.fetch = realFetch;
});

/** Keys that stand for the page's: open and close the panel with the strip's click, and ask. */
function Keys() {
	const teacher = useTeacher()!;
	const { pathname } = useLocation();
	const navigate = useNavigate();
	return (
		<>
			<span data-testid="path">{pathname}</span>
			<span data-testid="can-ask">{String(teacher.canAsk)}</span>
			<button type="button" data-testid="open-panel" onClick={() => teacher.setPanelOpen(true)} />
			<button type="button" data-testid="close-panel" onClick={() => teacher.setPanelOpen(false)} />
			<button type="button" data-testid="go-ask" onClick={() => void navigate("/ask")} />
			<button type="button" data-testid="ask-find" onClick={() => teacher.ask("Find sums in my files")} />
			<button type="button" data-testid="ask-due" onClick={() => teacher.ask("What's due?")} />
		</>
	);
}

const settle = () => act(() => new Promise((r) => setTimeout(r, 30)));
const q = (testid: string) => document.querySelector<HTMLElement>(`[data-testid="${testid}"]`);
const all = (testid: string) => [...document.querySelectorAll<HTMLElement>(`[data-testid="${testid}"]`)];
/** An element left out is checked as a boolean: a failed assert.equal would print the whole page. */
const absent = (testid: string, why = `${testid} is not there`) => assert.ok(q(testid) === null, why);
/** The panel's exit plays before it is taken away. */
const leave = () => act(() => new Promise((r) => setTimeout(r, 400)));
const text = (testid: string) => q(testid)?.textContent ?? null;
const click = async (testid: string) => {
	const el = q(testid);
	assert.ok(el !== null, `${testid} shows`);
	await act(async () => el.click());
	await settle();
};
/** A server event reaches the window. */
const fire = async (name: string, payload: unknown) => {
	await act(async () => void listeners.get(name)?.(JSON.stringify(payload)));
	await settle();
};
const connect = () => ({
	close() {},
	onOpen() {},
	onEvent: (name: string, cb: (raw: string) => void) => void listeners.set(name, cb),
});

async function mounted(run: () => Promise<void>, path = "/space") {
	const host = document.createElement("div");
	document.body.append(host);
	const root = createRoot(host);
	const render = async () => {
		await act(async () =>
			root.render(
				<MemoryRouter initialEntries={[path]}>
					<ServerEventsProvider connect={connect as never}>
						<AgentFolderProvider>
							<AgentSetupProvider>
								<TeacherProvider>
									<Keys />
								</TeacherProvider>
							</AgentSetupProvider>
						</AgentFolderProvider>
					</ServerEventsProvider>
				</MemoryRouter>,
			),
		);
		await settle();
	};
	try {
		await render();
		await run();
	} finally {
		await act(async () => root.unmount());
		await settle();
		host.remove();
	}
}

describe("the panel", () => {
	it("opens and closes with the strip, and is Follow and Activity with never a box to type in", async () => {
		await mounted(async () => {
			absent("teacher-panel");
			await click("open-panel");
			assert.ok(q("teacher-panel") !== null);
			assert.ok(q("activity-list") !== null, "Activity is its body");
			assert.ok(q("follow-stop") !== null || q("follow-start") !== null, "Follow is in the head");
			for (const gone of ["talk-chat", "talk-writing", "talk-send"]) absent(gone, gone);
			await click("close-panel");
			await leave();
			absent("teacher-panel");
		});
	});

	it("never opens by itself: not for a card that waits, not for a chat that was asked", async () => {
		talkChats = [chat("chat_a", true)];
		await mounted(async () => {
			await fire("lesson-work", { chatId: "chat_a", asking: true });
			absent("teacher-panel", "a card waits: the strip lights, the panel stays shut");
			await fire("turn-settled", { chatId: "chat_a" });
			absent("teacher-panel");
		});
	});

	it("opening a page with its own box for the teacher closes it, and it can be opened there", async () => {
		await mounted(async () => {
			await click("open-panel");
			assert.ok(q("teacher-panel") !== null);
			await click("go-ask");
			await leave();
			absent("teacher-panel", "the Ask page shows the teacher's work itself");
			await click("open-panel");
			assert.ok(q("teacher-panel") !== null, "the learner opened it there, so it stays");
		});
	});
});

describe("a line a page key hands the teacher", () => {
	it("makes a new chat, sends the line as its first message and opens the panel", async () => {
		await mounted(async () => {
			assert.equal(text("can-ask"), "true");
			absent("teacher-panel");
			await click("ask-find");
			assert.ok(q("teacher-panel") !== null, "the panel opens");
			assert.deepEqual(calls, [
				{ url: "/api/chats", body: { kind: "talk", text: "Find sums in my files" } },
				{ url: "/api/chat", body: { chatId: "chat_new", input: { type: "text", text: "Find sums in my files" } } },
			]);
			absent("asked-unsent");
		});
	});

	it("a line that could not be made into a chat shows in You asked, and Try again sends it", async () => {
		makeFails = true;
		await mounted(async () => {
			await click("ask-find");
			assert.equal(calls.length, 1, "the chat was not made, so no message");
			assert.match(text("asked-unsent") ?? "", /Find sums in my files/);
			assert.match(text("asked-unsent") ?? "", /It didn't go through\./);
			makeFails = false;
			await click("asked-retry");
			absent("asked-unsent", "it went");
			assert.deepEqual(calls.slice(1).map((c) => c.url), ["/api/chats", "/api/chat"]);
		});
	});

	it("a second key pressed while the first line is on its way is sent too, and the same key pressed twice sends once", async () => {
		await mounted(async () => {
			await act(async () => {
				for (const key of ["ask-find", "ask-due", "ask-find"]) q(key)!.click();
			});
			assert.deepEqual(calls.filter((c) => c.url === "/api/chats").map((c) => c.body.text), ["Find sums in my files", "What's due?"]);
			assert.equal(calls.filter((c) => c.url === "/api/chat").length, 2);
		});
	});

	it("a message that did not go through is unsent too", async () => {
		sendFails = true;
		await mounted(async () => {
			await click("ask-find");
			assert.ok(q("asked-unsent") !== null);
			sendFails = false;
			await click("asked-retry");
			absent("asked-unsent");
			assert.deepEqual(calls.map((c) => c.url), ["/api/chats", "/api/chat", "/api/chat"], "Try again sends into the chat already made");
		});
	});
});

describe("You asked", () => {
	it("a chat of the Ask page that the teacher works in is a row with its Stop, which stops its reply", async () => {
		talkChats = [chat("chat_a", true), chat("chat_b")];
		await mounted(async () => {
			await click("open-panel");
			assert.equal(all("asked-row").length, 1, "the chat at rest has no row");
			const row = q("asked-row")!;
			assert.equal(row.getAttribute("data-state"), "working");
			assert.match(row.textContent ?? "", /Chat chat_a/);
			await click("asked-stop");
			assert.deepEqual(calls.at(-1), { url: "/api/activity/abort", body: { kind: "turn", id: "chat_a" } });
		});
	});

	it("when it rests, the row says it replied, and Read opens the chat on the Ask page", async () => {
		talkChats = [chat("chat_a", true)];
		await mounted(async () => {
			await click("open-panel");
			talkChats = [chat("chat_a")];
			await fire("turn-settled", { chatId: "chat_a" });
			const row = q("asked-row")!;
			assert.equal(row.getAttribute("data-state"), "replied");
			assert.match(text("asked-says") ?? "", /replied$/);
			assert.equal(text("asked-open"), "Read");
			absent("asked-stop");
			await click("asked-open");
			assert.equal(text("path"), "/ask/chat_a");
			assert.equal(all("asked-row").length, 0, "its page is on screen, which says it all");
		});
	});

	it("a reply that was stopped or failed is not an answer to read", async () => {
		talkChats = [chat("chat_a", true)];
		await mounted(async () => {
			await click("open-panel");
			talkChats = [chat("chat_a", false, false)];
			await fire("turn-settled", { chatId: "chat_a" });
			assert.equal(all("asked-row").length, 0);
		});
	});

	it("a chat whose card waits says it needs the learner, and Answer opens it", async () => {
		talkChats = [chat("chat_a", true)];
		await mounted(async () => {
			await click("open-panel");
			await fire("lesson-work", { chatId: "chat_a", asking: true });
			const row = q("asked-row")!;
			assert.equal(row.getAttribute("data-state"), "needs you");
			assert.match(text("asked-says") ?? "", /needs you$/);
			assert.equal(text("asked-open"), "Answer");
			await click("asked-open");
			assert.equal(text("path"), "/ask/chat_a");
		});
	});

	it("leaves out the chat on screen", async () => {
		talkChats = [chat("chat_a", true), chat("chat_b", true)];
		await mounted(async () => {
			await click("open-panel");
			assert.equal(all("asked-row").length, 2, "on another page both show");
		});
		await mounted(async () => {
			await click("open-panel");
			assert.equal(all("asked-row").length, 1);
			assert.match(q("asked-row")?.textContent ?? "", /chat_b/);
		}, "/ask/chat_a");
	});
});

describe("Restart now during a turn", () => {
	it("asks first, in the teacher's name", async () => {
		const host = document.createElement("div");
		document.body.append(host);
		const root = createRoot(host);
		let restarted = 0;
		try {
			await act(async () => root.render(<RestartDialog name="Ada" open onLater={() => {}} onRestart={() => restarted++} />));
			assert.equal(document.querySelector('[data-testid="restart-dialog"] p')?.textContent, "Ada is answering you. Restarting stops Ada.");
			await click("restart-now");
			assert.ok(restarted === 1);
		} finally {
			await act(async () => root.unmount());
			host.remove();
		}
	});
});
