import { createContext, useCallback, useContext, useEffect, useMemo, useState, type ReactNode } from "react";
import { kbdEventForAction } from "@/shared/core";
import { useSpaces } from "@/frontend/components/space-context";
import { useSpaceTreeRead, type SpaceTreeState } from "./space-tree-api";

interface FileTreeContextValue {
	open: boolean;
	setOpen: (next: boolean) => void;
	toggle: () => void;
	/** Active space id whose tree is shared when mounted by either the Files tab or the drawer. */
	sharedSpaceId: string | null;
	sharedTree: SpaceTreeState;
	/** Register a consumer of the active space's tree so it only fetches while visible. */
	acquireShared: () => () => void;
}

const FileTreeContext = createContext<FileTreeContextValue | null>(null);

export function FileTreeProvider({ children }: { children: ReactNode }) {
	const { active } = useSpaces();
	const [open, setOpen] = useState(false);
	const [consumers, setConsumers] = useState(0);
	const toggle = useCallback(() => setOpen((o) => !o), []);
	const acquireShared = useCallback(() => {
		setConsumers((n) => n + 1);
		return () => setConsumers((n) => Math.max(0, n - 1));
	}, []);

	useEffect(() => {
		const ev = kbdEventForAction("toggle-file-tree");
		const onKey = () => setOpen((o) => !o);
		window.addEventListener(ev, onKey);
		return () => window.removeEventListener(ev, onKey);
	}, []);

	// Fetch the active space's tree once while any tree surface (Files Folders view or drawer) needs it.
	const sharedTree = useSpaceTreeRead(consumers > 0 ? active : null);

	const value = useMemo(
		() => ({ open, setOpen, toggle, sharedSpaceId: active, sharedTree, acquireShared }),
		[open, toggle, active, sharedTree, acquireShared],
	);
	return <FileTreeContext.Provider value={value}>{children}</FileTreeContext.Provider>;
}

export function useFileTreeDrawer(): Pick<FileTreeContextValue, "open" | "setOpen" | "toggle"> | null {
	return useContext(FileTreeContext);
}

/** One owner for the active space's folder tree; another space gets its own read. */
export function useSpaceTree(spaceId: string | null): SpaceTreeState {
	const ctx = useContext(FileTreeContext);
	const isShared = ctx !== null && spaceId !== null && spaceId === ctx.sharedSpaceId;
	const acquire = ctx?.acquireShared;
	useEffect(() => {
		if (!isShared || !acquire) return;
		return acquire();
	}, [isShared, acquire]);
	const own = useSpaceTreeRead(isShared ? null : spaceId);
	return isShared ? ctx.sharedTree : own;
}
