/**
 * SpaceProvider uses useServerResource: it re-reads the space list when the server events
 * channel reconnects, and an older slow response never overwrites a newer one.
 */
import React, { act } from "react";
(globalThis as Record<string, unknown>).React = React;
(globalThis as Record<string, unknown>).IS_REACT_ACT_ENVIRONMENT = true;

import assert from "node:assert/strict";
import { afterEach, describe, it } from "node:test";
import { parseHTML } from "linkedom";

const dom = parseHTML("<html><body></body></html>");
(dom.document as unknown as { oninput: null }).oninput = null;
Object.assign(globalThis, {
	window: dom.window,
	document: dom.document,
	Element: dom.window.Element,
	HTMLElement: dom.window.HTMLElement,
	Node: dom.window.Node,
});

const { createRoot } = await import("react-dom/client");
const { ServerEventsProvider } = await import("../../src/frontend/components/server-events.tsx");
const { SpaceProvider, useSpaces } = await import("../../src/frontend/components/space-context.tsx");

const realFetch = globalThis.fetch;
afterEach(() => {
	globalThis.fetch = realFetch;
	document.body.innerHTML = "";
});

function Probe() {
	const { spaces, loaded } = useSpaces();
	return (
		<div data-testid="probe" data-loaded={String(loaded)}>
			{spaces.map((s) => s.name).join(",")}
		</div>
	);
}

describe("SpaceProvider", () => {
	it("re-reads on reconnect and lets the newest response win when replies land out of order", async () => {
		let onOpenCb: (() => void) | null = null;
		const resolvers: Array<(body: unknown) => void> = [];
		globalThis.fetch = (async () =>
			new Promise<Response>((resolve) => {
				resolvers.push((body) => resolve(new Response(JSON.stringify(body), { status: 200, headers: { "content-type": "application/json" } })));
			})) as typeof fetch;

		const host = document.createElement("div");
		document.body.appendChild(host);
		const root = createRoot(host);
		await act(async () => {
			root.render(
				<ServerEventsProvider
					connect={
						(() => ({
							onEvent() {},
							onOpen(cb: () => void) {
								onOpenCb = cb;
							},
							close() {},
						})) as never
					}
				>
					<SpaceProvider initialActive={null}>
						<Probe />
					</SpaceProvider>
				</ServerEventsProvider>,
			);
		});

		assert.equal(resolvers.length, 1, "mount reads /api/spaces");
		// A reconnect opens the events channel and triggers a resync read.
		await act(async () => {
			onOpenCb?.();
		});
		assert.equal(resolvers.length, 2, "reconnect triggers a fresh /api/spaces read");

		// Second (newer) reply arrives first, then the first (stale) reply arrives later.
		await act(async () => {
			resolvers[1]!({ spaces: [{ id: "spc_new", name: "Newer" }] });
		});
		assert.equal(host.querySelector('[data-testid="probe"]')?.textContent, "Newer");

		await act(async () => {
			resolvers[0]!({ spaces: [{ id: "spc_old", name: "Stale" }] });
		});
		assert.equal(host.querySelector('[data-testid="probe"]')?.textContent, "Newer", "stale reply must not overwrite newer list");
		assert.equal(host.querySelector('[data-testid="probe"]')?.getAttribute("data-loaded"), "true");

		await act(async () => root.unmount());
	});
});
