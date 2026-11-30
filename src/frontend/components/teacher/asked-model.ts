/**
 * "You asked" in the teacher's Activity: the Ask page's chats the teacher
 * works in, waits in or has just answered, while their own page is not the
 * one on screen. Pure.
 */
import type { TalkChat } from "@/shared/core";

export type AskedState = "working" | "needs you" | "replied";

export interface AskedRow {
	id: string;
	title: string;
	state: AskedState;
}

/**
 * The rows, newest first as the chats are. `waiting`: the chats whose card
 * waits to be allowed. `replied`: the chats answered while their page was
 * shut (keepReplied). `shown`: the chat on screen, whose own thread says all
 * of this.
 */
export function askedRows(chats: readonly TalkChat[], waiting: readonly string[], replied: readonly string[], shown: string | null): AskedRow[] {
	return chats.flatMap((c): AskedRow[] => {
		if (c.id === shown) return [];
		const state = chatState(c, waiting) ?? (replied.includes(c.id) ? "replied" : null);
		return state ? [{ id: c.id, title: c.title, state }] : [];
	});
}

/** What a chat's teacher does now: it waits for the learner (`waiting` names that chat), works, or neither. */
export function chatState(chat: TalkChat, waiting: readonly string[]): Exclude<AskedState, "replied"> | null {
	return waiting.includes(chat.id) ? "needs you" : chat.running ? "working" : null;
}

/**
 * The chats answered while their page was shut, after a read of the chats.
 * One that ran at the last read (`before`) and rests now joins when the
 * server says its reply ended whole: a stopped or failed one is no answer to
 * read. One that runs again, is on screen (`shown`) or is gone leaves.
 */
export function keepReplied(replied: readonly string[], before: readonly TalkChat[], now: readonly TalkChat[], shown: string | null): string[] {
	const ran = new Set(before.filter((c) => c.running).map((c) => c.id));
	return now.filter((c) => !c.running && c.id !== shown && (replied.includes(c.id) || (ran.has(c.id) && c.answered))).map((c) => c.id);
}
