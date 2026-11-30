import { useEffect, useRef, useState } from "react";
import type { TalkChat } from "@/shared/core";
import { keepReplied } from "./asked-model";

/**
 * The Ask page's chats answered while their page was shut, for this app run
 * (asked-model.ts). `shown`: the chat on screen.
 */
export function useRepliedChats(chats: readonly TalkChat[] | null, shown: string | null): readonly string[] {
	const [replied, setReplied] = useState<readonly string[]>([]);
	const before = useRef<readonly TalkChat[]>([]);
	useEffect(() => {
		if (!chats) return;
		const ran = before.current;
		before.current = chats;
		setReplied((kept) => {
			const next = keepReplied(kept, ran, chats, shown);
			return next.length === kept.length && next.every((id, i) => id === kept[i]) ? kept : next;
		});
	}, [chats, shown]);
	return replied;
}
