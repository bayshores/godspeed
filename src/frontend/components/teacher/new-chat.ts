import type { ChatInput } from "@/shared/core";
import { jsonInit, send, type WriteResult } from "@/frontend/lib/api";

export const NOT_SENT = "Your message didn't go through.";

/** Makes a chat for its first line, which names it, on `model` when one was picked. Its id, or null when it was not made. */
export async function makeChat(text: string, model: string | null): Promise<string | null> {
	const made = await send("/api/chats", jsonInit("POST", { kind: "talk", text, ...(model ? { model } : {}) }));
	const id = (made.body as { id?: unknown } | null)?.id;
	return made.error || typeof id !== "string" ? null : id;
}

/** A line a page key hands the teacher: a new chat, and the line as its first message. */
export async function askInNewChat(line: string): Promise<WriteResult> {
	const chatId = await makeChat(line, null);
	if (chatId === null) return NOT_SENT;
	const input: ChatInput = { type: "text", text: line };
	const { error } = await send("/api/chat", jsonInit("POST", { chatId, input }));
	return error ? NOT_SENT : null;
}
