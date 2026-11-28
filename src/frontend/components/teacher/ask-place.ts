/** The Ask page: where the learner talks to the teacher outside a lesson, one chat per address. Pure. */
export const ASK_PAGE = "/ask";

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
