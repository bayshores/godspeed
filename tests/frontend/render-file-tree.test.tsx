/**
 * Live File Tree component tests: folder expand/collapse, keyboard navigation,
 * quick copy path, Mention in chat event dispatch, inline folder creation &
 * rename API calls.
 */
import React, { act } from "react";
(globalThis as Record<string, unknown>).React = React;

import assert from "node:assert/strict";
import { afterEach, describe, it, mock } from "node:test";
import type { Root } from "react-dom/client";
import { parseHTML } from "linkedom";
import type { SpaceTreeResponse, TreeNode } from "../../src/shared/core/index.ts";

const dom = parseHTML("<html><body></body></html>");
Object.assign(globalThis, {
	window: dom.window,
	document: dom.document,
	Element: dom.window.Element,
	HTMLElement: dom.window.HTMLElement,
	HTMLInputElement: dom.window.HTMLInputElement,
	HTMLTextAreaElement: dom.window.HTMLTextAreaElement,
	Node: dom.window.Node,
	CustomEvent: dom.window.CustomEvent,
	KeyboardEvent: dom.window.KeyboardEvent,
	IS_REACT_ACT_ENVIRONMENT: true,
	requestAnimationFrame: (callback: FrameRequestCallback) => setTimeout(() => callback(performance.now()), 0),
	cancelAnimationFrame: (id: number) => clearTimeout(id),
});
(dom.window.HTMLElement.prototype as unknown as { focus: () => void }).focus = () => {};
(dom.window.HTMLElement.prototype as unknown as { setSelectionRange: () => void }).setSelectionRange = () => {};
const stored = new Map<string, string>();
Object.defineProperty(dom.window, "localStorage", {
	configurable: true,
	value: {
		getItem: (k: string) => stored.get(k) ?? null,
		setItem: (k: string, v: string) => void stored.set(k, v),
		removeItem: (k: string) => void stored.delete(k),
		clear: () => stored.clear(),
	},
});
let copied = "";
Object.defineProperty(globalThis, "navigator", {
	configurable: true,
	value: {
		platform: "MacIntel",
		userAgent: "Mac",
		clipboard: {
			writeText: async (text: string) => {
				copied = text;
			},
		},
	},
});
(dom.document as unknown as { oninput: null }).oninput = null;

const { createRoot } = await import("react-dom/client");
const { MemoryRouter } = await import("react-router");
const { FileTree } = await import("../../src/frontend/components/files/file-tree.tsx");
const { MENTION_EVENT } = await import("../../src/frontend/components/files/mention-bridge.ts");

const TREE: SpaceTreeResponse = {
	linkedRoot: "/Users/me/Course",
	truncated: false,
	maxEntries: 2000,
	copiedFiles: [],
	tree: [
		{
			kind: "dir",
			name: "Lectures",
			relPath: "Lectures",
			children: [
				{
					kind: "file",
					name: "lec1.pdf",
					relPath: "Lectures/lec1.pdf",
					size: 1024,
					supported: true,
					fileId: "f_1",
					spaceKind: "study",
					status: "ready",
				},
			],
		},
		{
			kind: "file",
			name: "readme.md",
			relPath: "readme.md",
			size: 400,
			supported: true,
			fileId: "f_2",
			spaceKind: "info",
			status: "ready",
		},
	],
};

let container: HTMLElement | null = null;
let root: Root | null = null;

afterEach(async () => {
	if (root) {
		await act(async () => root!.unmount());
		root = null;
	}
	container?.remove();
	container = null;
	stored.clear();
	copied = "";
	mock.restoreAll();
});

async function mountTree(selectedKey: string | null = null, onSelect: (n: TreeNode | null) => void = () => {}) {
	container = document.createElement("div");
	document.body.appendChild(container);
	root = createRoot(container);
	await act(async () => {
		root!.render(
			<MemoryRouter>
				<FileTree spaceId="spc_1" tree={TREE} loading={false} selectedKey={selectedKey} onSelectNode={onSelect} showFilter />
			</MemoryRouter>,
		);
	});
	return container;
}

function keyDown(el: Element, key: string) {
	el.dispatchEvent(Object.assign(new dom.window.Event("keydown", { bubbles: true, cancelable: true }), { key }));
}

function setInputValue(input: HTMLInputElement, value: string) {
	const setter = Object.getOwnPropertyDescriptor(dom.window.HTMLInputElement.prototype, "value")?.set;
	setter?.call(input, value);
	input.dispatchEvent(new dom.window.Event("input", { bubbles: true }));
}

describe("FileTree", () => {
	it("expands folders on click, copies full path, and dispatches mention event", async () => {
		const el = await mountTree();
		assert.ok(el.querySelector('[data-testid="tree-row-Lectures"]'));
		assert.equal(el.querySelector('[data-testid="tree-row-Lectures/lec1.pdf"]'), null);

		await act(async () => {
			(el.querySelector('[data-testid="tree-select-Lectures"]') as HTMLButtonElement).click();
		});
		assert.ok(el.querySelector('[data-testid="tree-row-Lectures/lec1.pdf"]'));

		await act(async () => {
			(el.querySelector('[data-testid="tree-copy-path-Lectures/lec1.pdf"]') as HTMLButtonElement).click();
		});
		assert.equal(copied, "/Users/me/Course/Lectures/lec1.pdf");

		let mentioned = "";
		const listener = (e: Event) => {
			e.preventDefault();
			mentioned = (e as CustomEvent<{ text: string }>).detail.text;
		};
		window.addEventListener(MENTION_EVENT, listener);
		try {
			await act(async () => {
				(el.querySelector('[data-testid="tree-mention-readme.md"]') as HTMLButtonElement).click();
			});
			assert.equal(mentioned, "`readme.md`");
		} finally {
			window.removeEventListener(MENTION_EVENT, listener);
		}
	});

	it("supports arrow keyboard navigation, F2 inline rename, and New folder API calls", async () => {
		const calls: { url: string; method: string; body: unknown }[] = [];
		mock.method(globalThis, "fetch", async (url: string, init?: RequestInit) => {
			calls.push({ url, method: init?.method ?? "GET", body: init?.body ? JSON.parse(String(init.body)) : null });
			return new Response(JSON.stringify({ ok: true }), { status: 200, headers: { "content-type": "application/json" } });
		});

		let picked: TreeNode | null = null;
		const el = await mountTree("linked:Lectures", (n) => {
			picked = n;
		});
		const treeEl = el.querySelector('[data-testid="file-tree"]') as HTMLElement;

		// ArrowDown moves selection from Lectures to readme.md.
		await act(async () => {
			keyDown(treeEl, "ArrowDown");
		});
		assert.equal((picked as TreeNode | null)?.relPath, "readme.md");

		// F2 opens inline rename for the selected entry and Enter sends PUT /tree/move.
		await act(async () => {
			keyDown(treeEl, "F2");
		});
		const renameInput = el.querySelector('[data-testid="tree-rename-input"]') as HTMLInputElement;
		assert.ok(renameInput);
		await act(async () => {
			setInputValue(renameInput, "Week 1");
			keyDown(renameInput, "Enter");
		});
		assert.deepEqual(calls[0], {
			url: "/api/spaces/spc_1/tree/move",
			method: "PUT",
			body: { fromPath: "Lectures", toPath: "Week 1" },
		});

		// Clicking New folder opens the inline folder input and Enter sends POST /tree/folder.
		await act(async () => {
			(el.querySelector('[data-testid="tree-new-folder"]') as HTMLButtonElement).click();
		});
		const newInput = el.querySelector('[data-testid="tree-new-folder-input"]') as HTMLInputElement;
		assert.ok(newInput);
		await act(async () => {
			setInputValue(newInput, "Labs");
			keyDown(newInput, "Enter");
		});
		assert.deepEqual(calls[1], {
			url: "/api/spaces/spc_1/tree/folder",
			method: "POST",
			body: { parentPath: "Lectures", name: "Labs" },
		});
	});
});
