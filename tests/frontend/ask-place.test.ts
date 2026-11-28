import assert from "node:assert/strict";
import { describe, it } from "node:test";
import { ASK_PAGE, askChat, askHref, isAskPage } from "../../src/frontend/components/teacher/ask-place.ts";

describe("the Ask page's addresses", () => {
	it("a new chat is the page itself, and a chat is under it", () => {
		assert.equal(askHref(null), ASK_PAGE);
		assert.equal(askHref("chat_1"), "/ask/chat_1");
	});

	it("an id that needs encoding is encoded and read back", () => {
		const href = askHref("a b/c?");
		assert.equal(href, "/ask/a%20b%2Fc%3F");
		assert.equal(askChat(href), "a b/c?");
	});

	it("knows the Ask page and its chats, and no other page", () => {
		for (const path of ["/ask", "/ask/chat_1"]) assert.equal(isAskPage(path), true, path);
		for (const path of ["/", "/asked", "/asking/x", "/chat/ask", "/space/ask", "/settings"]) assert.equal(isAskPage(path), false, path);
	});

	it("reads the chat from the address; none for a new chat or another page", () => {
		assert.equal(askChat("/ask/chat_1"), "chat_1");
		assert.equal(askChat("/ask"), null);
		assert.equal(askChat("/"), null);
		assert.equal(askChat("/chat/chat_1"), null);
	});
});
