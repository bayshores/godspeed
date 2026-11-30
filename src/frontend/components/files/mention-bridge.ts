/**
 * Decoupled "Mention in chat" bridge between the File Tree and any mounted
 * LessonBox (Ask page or Lesson page). If a writing box is on screen, it
 * intercepts the event and inserts the reference directly; otherwise we append
 * it to the new Ask chat draft and navigate to /ask.
 */
import { mentionTextFor } from "@/shared/core";
import { ASK_PAGE } from "@/frontend/components/teacher/ask-place";
import { appendAskDraft } from "@/frontend/components/teacher/use-talk-box";

export const MENTION_EVENT = "lh:insert-mention";

export interface MentionDetail {
	text: string;
}

/** Inserts a clean file reference into the active Ask/Lesson box, or opens Ask pre-filled. */
export function mentionInChat(relPath: string, navigate: (to: string) => void): void {
	const text = mentionTextFor(relPath);
	const event = new CustomEvent<MentionDetail>(MENTION_EVENT, { detail: { text }, cancelable: true });
	const unhandled = window.dispatchEvent(event);
	if (unhandled) {
		appendAskDraft((prev) => appendMentionText(prev, text));
		navigate(ASK_PAGE);
	}
}

/** Appends `mention` onto `current` with clean spacing. */
export function appendMentionText(current: string, mention: string): string {
	const trimmed = current.trimEnd();
	return trimmed ? `${trimmed} ${mention} ` : `${mention} `;
}
