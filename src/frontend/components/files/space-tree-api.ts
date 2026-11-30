/**
 * Space folder tree reads and mutations (/api/spaces/:id/tree*).
 * Every write emits `folder-tree-changed` (and `spaces-changed` when tracked
 * files change) on the server. The active space's tree read is shared through
 * FileTreeProvider (`file-tree-context.tsx`) so the Files tab and Quick Drawer
 * never maintain two copies of the same space's tree.
 */
import { useMemo } from "react";
import type { SpaceTreeResponse } from "@/shared/core";
import { jsonInit, send, type WriteResult } from "@/frontend/lib/api";
import { useServerResource } from "@/frontend/components/use-server-resource";
import { spaceUrl } from "./space-record";

export interface SpaceTreeState {
	tree: SpaceTreeResponse | null;
	loading: boolean;
	failed: boolean;
	reload: () => Promise<void>;
}

/** Direct server read for one space's tree; callers should go through `useSpaceTree` in `file-tree-context.tsx`. */
export function useSpaceTreeRead(spaceId: string | null): SpaceTreeState {
	const url = spaceId ? `${spaceUrl(spaceId)}/tree` : null;
	const on = useMemo(
		() =>
			spaceId
				? {
						"folder-tree-changed": (e: { spaceId: string }) => e.spaceId === spaceId,
						"spaces-changed": true as const,
					}
				: undefined,
		[spaceId],
	);
	const { value, error, reload } = useServerResource<SpaceTreeResponse>(url, { on });
	const loading = url !== null && value === null && error === null;
	return useMemo(
		() => ({ tree: value ?? null, loading, failed: error !== null, reload }),
		[value, loading, error, reload],
	);
}

export async function createTreeFolder(spaceId: string, parentPath: string, name: string): Promise<WriteResult> {
	return (await send(`${spaceUrl(spaceId)}/tree/folder`, jsonInit("POST", { parentPath, name }))).error;
}

export async function moveTreeEntry(spaceId: string, fromPath: string, toPath: string): Promise<WriteResult> {
	return (await send(`${spaceUrl(spaceId)}/tree/move`, jsonInit("PUT", { fromPath, toPath }))).error;
}

export async function trashTreeEntry(spaceId: string, path: string): Promise<WriteResult> {
	return (await send(`${spaceUrl(spaceId)}/tree/entry`, jsonInit("DELETE", { path }))).error;
}

export async function uploadToTreeFolder(spaceId: string, parentPath: string, files: readonly File[]): Promise<WriteResult> {
	if (files.length === 0) return null;
	const form = new FormData();
	form.append("parentPath", parentPath);
	for (const f of files) form.append("files", f);
	const { error, body } = await send(`${spaceUrl(spaceId)}/tree/upload`, { method: "POST", body: form });
	if (error) return error;
	const results = (body as { results?: { name: string; ok: boolean; error?: string }[] } | null)?.results ?? [];
	const failed = results.filter((r) => !r.ok);
	return failed.length > 0 ? failed.map((r) => r.error ?? r.name).join("\n") : null;
}

export function treePreviewUrl(spaceId: string, target: { path?: string; fileId?: string }): string {
	const params = new URLSearchParams();
	if (target.fileId) params.set("fileId", target.fileId);
	else if (target.path) params.set("path", target.path);
	return `${spaceUrl(spaceId)}/tree/preview?${params.toString()}`;
}

export function treePdfPageUrl(spaceId: string, target: { path?: string; fileId?: string }, page: number, version?: string): string {
	const params = new URLSearchParams();
	if (target.fileId) params.set("fileId", target.fileId);
	else if (target.path) params.set("path", target.path);
	params.set("page", String(page));
	if (version) params.set("v", version);
	return `${spaceUrl(spaceId)}/tree/preview?${params.toString()}`;
}
