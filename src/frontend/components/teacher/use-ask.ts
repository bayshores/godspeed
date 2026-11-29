import { useCallback, useRef, useState } from "react";
import { askInNewChat } from "./new-chat";

/**
 * The lines a page key hands the teacher. Each is a new chat with the line as its first message,
 * sent on its own, so a second key pressed meanwhile is sent too; the same line pressed again
 * while it is on its way is sent once. A line that did not go through is kept (`unsent`), and
 * `retry` sends it again into the chat the first try made, if it made one.
 */
export function useAsk(openPanel: () => void): { ask: (line: string) => void; unsent: readonly string[]; retry: (line: string) => void } {
	const [unsent, setUnsent] = useState<readonly string[]>([]);
	const going = useRef(new Set<string>());
	// The chat a try made for a line that then did not go: the next try sends into it.
	const made = useRef(new Map<string, string>());
	const retry = useCallback(async (line: string) => {
		if (going.current.has(line)) return;
		going.current.add(line);
		setUnsent((all) => all.filter((l) => l !== line));
		const { chatId, sent } = await askInNewChat(line, made.current.get(line) ?? null);
		going.current.delete(line);
		if (sent) {
			made.current.delete(line);
			return;
		}
		if (chatId !== null) made.current.set(line, chatId);
		setUnsent((all) => [...all, line]);
	}, []);
	const ask = useCallback(
		(line: string) => {
			openPanel();
			void retry(line);
		},
		[openPanel, retry],
	);
	return { ask, unsent, retry: useCallback((line: string) => void retry(line), [retry]) };
}
