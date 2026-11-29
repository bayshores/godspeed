/**
 * The overdue corner card: one overdue deadline asks about it by name; two or more show a
 * "Which of these are done?" list whose Mark done saves only ticked items and whose Not yet
 * waves off only unticked items.
 */
import React, { act } from "react";
(globalThis as Record<string, unknown>).React = React;

import assert from "node:assert/strict";
import { afterEach, describe, it } from "node:test";
import type { Root } from "react-dom/client";
import { parseHTML } from "linkedom";
import type { OpenDeadline } from "../../src/frontend/components/deadlines-model.ts";
import type { TeacherApi } from "../../src/frontend/components/teacher/teacher-context.ts";

const dom = parseHTML("<!doctype html><html><body></body></html>");
(dom.document as unknown as { oninput: null }).oninput = null;
Object.assign(globalThis, {
	window: dom.window,
	document: dom.document,
	Element: dom.window.Element,
	HTMLElement: dom.window.HTMLElement,
	Node: dom.window.Node,
	CustomEvent: dom.window.CustomEvent,
	IS_REACT_ACT_ENVIRONMENT: true,
	ResizeObserver: class {
		observe() {}
		unobserve() {}
		disconnect() {}
	},
});

const { createRoot } = await import("react-dom/client");
const { MemoryRouter } = await import("react-router");
const { SpaceNotice } = await import("../../src/frontend/components/space-notice.tsx");
const { ServerEventsProvider } = await import("../../src/frontend/components/server-events.tsx");
const { SpaceProvider } = await import("../../src/frontend/components/space-context.tsx");
const { OpenDeadlinesProvider } = await import("../../src/frontend/components/use-open-deadlines.tsx");
const { SoundProvider } = await import("../../src/frontend/components/sounds.tsx");
const { TeacherContext } = await import("../../src/frontend/components/teacher/teacher-context.ts");
const { PeekSheet } = await import("../../src/frontend/components/strip/peek-sheet.tsx");

const originalFetch = globalThis.fetch;
const calls: { method: string; url: string; body?: unknown }[] = [];
let root: Root | undefined;

function daysAgo(n: number): string {
	const d = new Date(Date.now() - n * 86_400_000);
	const y = d.getFullYear();
	const m = String(d.getMonth() + 1).padStart(2, "0");
	const day = String(d.getDate()).padStart(2, "0");
	return `${y}-${m}-${day}`;
}

function d(id: string, name: string, date: string, spaceId = "spc_21", spaceName = "CSE 21"): OpenDeadline {
	return { id, kind: "homework", name, date, time: "23:59", fileIds: [], done: false, spaceId, spaceName };
}

async function mount(initialDeadlines: OpenDeadline[]) {
	let list = [...initialDeadlines];
	const asked = new Set<string>();
	globalThis.fetch = (async (input: RequestInfo | URL, init?: RequestInit) => {
		const url = String(input);
		const method = init?.method ?? "GET";
		if (method !== "GET") {
			const body = typeof init?.body === "string" ? JSON.parse(init.body) : undefined;
			calls.push({ method, url, body });
			const doneMatch = url.match(/^\/api\/spaces\/[^/]+\/deadlines\/([^/]+)$/);
			if (method === "PUT" && doneMatch && body?.done === true) {
				list = list.filter((item) => item.id !== doneMatch[1]);
			}
			const notYetMatch = url.match(/^\/api\/deadlines\/[^/]+\/([^/]+)\/not-yet$/);
			if (method === "POST" && notYetMatch) {
				asked.add(notYetMatch[1]!);
			}
			return Response.json({ ok: true });
		}
		if (url === "/api/spaces") return Response.json({ spaces: [{ id: "spc_21", name: "CSE 21", color: 2 }, { id: "spc_29", name: "CSE 29", color: 3 }] });
		if (url.startsWith("/api/deadlines")) return Response.json({ deadlines: list, doneToday: [], overdueAsked: [...asked], gaps: [] });
		return Response.json({ ok: true });
	}) as typeof fetch;

	const host = document.createElement("div");
	document.body.append(host);
	root = createRoot(host);
	const connect = () => ({ onEvent() {}, onOpen() {}, close() {} });
	const teacher = { name: "Claude", canAsk: false, ask() {} } as unknown as TeacherApi;
	await act(async () => {
		root!.render(
			<MemoryRouter initialEntries={["/space/files"]}>
				<ServerEventsProvider connect={connect as never}>
					<SoundProvider>
						<SpaceProvider initialActive="spc_21">
							<OpenDeadlinesProvider>
								<TeacherContext.Provider value={teacher}>
									<PeekSheet>
										<SpaceNotice />
									</PeekSheet>
								</TeacherContext.Provider>
							</OpenDeadlinesProvider>
						</SpaceProvider>
					</SoundProvider>
				</ServerEventsProvider>
			</MemoryRouter>,
		);
	});
	await act(async () => {
		await new Promise((r) => setTimeout(r, 30));
	});
}

const q = (id: string) => document.querySelector<HTMLElement>(`[data-testid="${id}"]`);

afterEach(async () => {
	await act(async () => root?.unmount());
	document.body.innerHTML = "";
	root = undefined;
	calls.length = 0;
	globalThis.fetch = originalFetch;
});

describe("The overdue notice card", () => {
	it("keeps the single-item card when only one deadline is overdue", async () => {
		await mount([d("d1", "HW 4", daysAgo(2))]);
		assert.match(q("overdue-notice")!.textContent!, /Is HW 4 done\?/);
		assert.equal(q("overdue-notice-list"), null);
		assert.equal((q("overdue-notice-done") as HTMLButtonElement).disabled, false);
		assert.equal((q("overdue-notice-not-yet") as HTMLButtonElement).disabled, false);
	});

	it("lists multiple overdue deadlines with tick boxes, saves ticked ones, and waves off unticked ones", async () => {
		await mount([d("d1", "HW 4", daysAgo(2)), d("d2", "Lab 2", daysAgo(1), "spc_29", "CSE 29")]);
		assert.match(q("overdue-notice")!.textContent!, /Which of these are done\?/);
		assert.ok(q("overdue-notice-list"));
		const doneBtn = () => q("overdue-notice-done") as HTMLButtonElement;
		const notYetBtn = () => q("overdue-notice-not-yet") as HTMLButtonElement;
		assert.equal(doneBtn().disabled, true, "Mark done waits for at least one tick");
		assert.equal(notYetBtn().disabled, false);

		// Tick both -> Not yet disables because nothing is left unticked.
		await act(async () => {
			q("overdue-notice-check-d1")!.click();
			q("overdue-notice-check-d2")!.click();
		});
		assert.equal(doneBtn().disabled, false);
		assert.equal(notYetBtn().disabled, true);

		// Untick d2 and save d1 as done.
		await act(async () => {
			q("overdue-notice-check-d2")!.click();
		});
		await act(async () => {
			doneBtn().click();
		});
		assert.deepEqual(calls, [{ method: "PUT", url: "/api/spaces/spc_21/deadlines/d1", body: { done: true } }]);
		// With d2 alone left, the card drops back to the single-item question.
		assert.match(q("overdue-notice")!.textContent!, /Is Lab 2 done\?/);
		assert.equal(q("overdue-notice-list"), null);
	});

	it("posts not-yet for every unticked deadline in a multi-item card", async () => {
		await mount([d("d1", "HW 4", daysAgo(2)), d("d2", "Lab 2", daysAgo(1), "spc_29", "CSE 29")]);
		await act(async () => {
			q("overdue-notice-not-yet")!.click();
		});
		assert.deepEqual(
			calls.map((c) => `${c.method} ${c.url}`),
			["POST /api/deadlines/spc_21/d1/not-yet", "POST /api/deadlines/spc_29/d2/not-yet"],
		);
		assert.equal(q("overdue-notice"), null);
	});
});
