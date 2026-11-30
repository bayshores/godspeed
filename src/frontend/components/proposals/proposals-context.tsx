import { createContext, useCallback, useContext, useMemo, type ReactNode } from "react";
import { readProposals, type FilesProposal, type WorkspaceProposal } from "@/shared/core";
import { useServerResource } from "@/frontend/components/use-server-resource";
import { jsonInit, send, type WriteResult } from "@/frontend/lib/api";

interface ProposalsContextValue {
	proposals: readonly WorkspaceProposal[];
	count: number;
	filesProposalFor: (spaceId: string | null) => FilesProposal | null;
	decideFiles: (spaceId: string, extractIds: readonly string[], keepSearchableIds: readonly string[]) => Promise<WriteResult>;
	runCheck: (spaceId: string) => Promise<WriteResult>;
	skipCheck: (spaceId: string) => Promise<WriteResult>;
	buildFileFacts: (spaceId: string, fileId: string) => Promise<WriteResult>;
}

const EMPTY: ProposalsContextValue = {
	proposals: [],
	count: 0,
	filesProposalFor: () => null,
	decideFiles: async () => null,
	runCheck: async () => null,
	skipCheck: async () => null,
	buildFileFacts: async () => null,
};

const ProposalsContext = createContext<ProposalsContextValue>(EMPTY);

/**
 * Single browser owner of GET /api/proposals. Re-reads on "proposals-changed" and "spaces-changed"
 * so the Teacher's Panel, Strip, and Files page stay in sync without duplicate fetches.
 */
export function ProposalsProvider({ children }: { children: ReactNode }) {
	const { value: raw, reload } = useServerResource<unknown>("/api/proposals", {
		on: { "proposals-changed": true, "spaces-changed": true },
		debounceMs: 150,
	});
	const proposals = useMemo(() => (raw ? readProposals(raw) : []), [raw]);

	const filesProposalFor = useCallback(
		(spaceId: string | null): FilesProposal | null => {
			if (!spaceId) return null;
			return proposals.find((p): p is FilesProposal => p.kind === "files" && p.spaceId === spaceId) ?? null;
		},
		[proposals],
	);

	const decideFiles = useCallback(
		async (spaceId: string, extractIds: readonly string[], keepSearchableIds: readonly string[]): Promise<WriteResult> => {
			const { error } = await send(`/api/proposals/files/${encodeURIComponent(spaceId)}`, jsonInit("POST", { extractIds, keepSearchableIds }));
			if (!error) void reload();
			return error;
		},
		[reload],
	);

	const runCheck = useCallback(
		async (spaceId: string): Promise<WriteResult> => {
			const { error } = await send(`/api/proposals/checks/${encodeURIComponent(spaceId)}/run`, { method: "POST" });
			if (!error) void reload();
			return error;
		},
		[reload],
	);

	const skipCheck = useCallback(
		async (spaceId: string): Promise<WriteResult> => {
			const { error } = await send(`/api/proposals/checks/${encodeURIComponent(spaceId)}/skip`, { method: "POST" });
			if (!error) void reload();
			return error;
		},
		[reload],
	);

	const buildFileFacts = useCallback(
		async (spaceId: string, fileId: string): Promise<WriteResult> => {
			const { error } = await send(`/api/spaces/${encodeURIComponent(spaceId)}/files/${encodeURIComponent(fileId)}/build-facts`, { method: "POST" });
			if (!error) void reload();
			return error;
		},
		[reload],
	);

	const value = useMemo<ProposalsContextValue>(
		() => ({ proposals, count: proposals.length, filesProposalFor, decideFiles, runCheck, skipCheck, buildFileFacts }),
		[proposals, filesProposalFor, decideFiles, runCheck, skipCheck, buildFileFacts],
	);
	return <ProposalsContext.Provider value={value}>{children}</ProposalsContext.Provider>;
}

export function useProposals(): ProposalsContextValue {
	return useContext(ProposalsContext);
}
