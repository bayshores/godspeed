import { useCallback, useState } from "react";
import { isFolderAgent, type FolderAgent } from "@/shared/core";
import { hasWaitingFiles, useAttachmentDraft, type AttachmentDraft } from "@/frontend/components/lesson/attachment-tray";
import { readStorage, writeStorage } from "@/frontend/lib/storage";

/** Each chat's box keeps its words for this app run, across pages and chats, as its waiting files
 *  are kept (attachment-tray.tsx): a reload drops both together. "" is the new chat's. */
const boxWords = new Map<string, string>();

/** Whether a chat's writing box (null = new chat) holds unsent words or files. */
export function hasBoxDraft(chatId: string | null): boolean {
	const key = chatId ?? "";
	return (boxWords.get(key)?.trim().length ?? 0) > 0 || hasWaitingFiles(`ask:${key}`);
}

/** Updates the new Ask chat's draft before navigating there. */
export function appendAskDraft(update: (current: string) => string): void {
	boxWords.set("", update(boxWords.get("") ?? ""));
}
/** The model picked for the chat the box's next message makes, with the agent it is for. It is
 *  kept across a reload, so the pick reaches the server with that message. */
const NEXT_MODEL = "teacher-panel-next-model";

interface NextModel {
	agent: FolderAgent;
	model: string;
}

/** A chat's box: its words and files, which outlive the page, and the model the next new chat starts on. */
export interface Box {
	text: string;
	setText: (next: string | ((now: string) => string)) => void;
	files: AttachmentDraft;
	/** The model picked for the next new chat on `agent`; none for another agent's pick. */
	nextModel: (agent: FolderAgent | null) => string | null;
	/** Keeps a pick for the next new chat; null once a chat took it. */
	pickNext: (pick: NextModel | null) => void;
}

/** A kept pick that can't be read is no pick: the learner picks again. */
function readNext(): NextModel | null {
	try {
		const kept = JSON.parse(readStorage(NEXT_MODEL) ?? "null") as Partial<NextModel> | null;
		return kept && isFolderAgent(kept.agent) && typeof kept.model === "string" && kept.model ? { agent: kept.agent, model: kept.model } : null;
	} catch {
		return null;
	}
}

/** The box of chat `chatId` (null: the new chat's). Its user is drawn once per chat. */
export function useBox(chatId: string | null): Box {
	const key = chatId ?? "";
	const [text, show] = useState(() => boxWords.get(key) ?? "");
	const setText = useCallback(
		(next: string | ((now: string) => string)) => {
			const words = typeof next === "function" ? next(boxWords.get(key) ?? "") : next;
			if (words) boxWords.set(key, words);
			else boxWords.delete(key);
			show(words);
		},
		[key],
	);
	const [next, setNext] = useState(readNext);
	const nextModel = useCallback((agent: FolderAgent | null) => (next && next.agent === agent ? next.model : null), [next]);
	const pickNext = useCallback((pick: NextModel | null) => {
		writeStorage(NEXT_MODEL, pick && JSON.stringify(pick));
		setNext(pick);
	}, []);
	return { text, setText, files: useAttachmentDraft(`ask:${key}`), nextModel, pickNext };
}
