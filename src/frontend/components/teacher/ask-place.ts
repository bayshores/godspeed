import { localDay } from "@/shared/core";

/** The Ask page: where the learner talks to the teacher outside a lesson, one chat per address. Pure. */
export const ASK_PAGE = "/ask";

/** Router state carried when arriving on Ask from another page: resume today's chat if any. */
export const ASK_RESUME_STATE = { askResume: true } as const;

export function wantsAskResume(state: unknown): boolean {
	return typeof state === "object" && state !== null && (state as { askResume?: unknown }).askResume === true;
}

/** The newest Ask chat updated today (local day), or null when none was used today. */
export function todayAskChat(chats: readonly { id: string; updatedAt: string }[], nowMs: number = Date.now()): string | null {
	const today = localDay(nowMs);
	let best: { id: string; updatedAt: string } | null = null;
	for (const c of chats) {
		const at = Date.parse(c.updatedAt);
		if (Number.isNaN(at) || localDay(at) !== today) continue;
		if (!best || c.updatedAt > best.updatedAt) best = c;
	}
	return best?.id ?? null;
}

/** A chat's address on the Ask page; null is a new chat. */
export function askHref(id: string | null): string {
	return id === null ? ASK_PAGE : `${ASK_PAGE}/${encodeURIComponent(id)}`;
}

export function isAskPage(path: string): boolean {
	return path === ASK_PAGE || path.startsWith(`${ASK_PAGE}/`);
}

/** The chat the Ask page shows; null for a new chat and on every other page. */
export function askChat(path: string): string | null {
	const id = /^\/ask\/([^/]+)/.exec(path)?.[1];
	return id === undefined ? null : decodeURIComponent(id);
}
