import { useEffect, useLayoutEffect, useMemo, useState } from "react";
import { createPortal } from "react-dom";
import { useLocation, useNavigate } from "react-router";
import { fullPathFor, treeNodeKey, type TreeNode } from "@/shared/core";
import { CopyButton } from "@/frontend/components/copy-button";
import { usePresence } from "@/frontend/components/presence";
import { sessionFindHasForegroundLayer } from "@/frontend/components/session-find";
import { useSpaces } from "@/frontend/components/space-context";
import { stripWidth } from "@/frontend/components/strip/strip-dom";
import { panelLayout, readDockPush } from "@/frontend/components/teacher/dock-model";
import { BarWindow, observeBar } from "@/frontend/components/ui/bar-window";
import { SMALL_BTN } from "@/frontend/components/ui/card-parts";
import { SELECT } from "@/frontend/components/ui/field";
import type { PaneBounds } from "@/frontend/components/ui/pane-width-model";
import { PixelIcon } from "@/frontend/components/ui/pixel-icon";
import { ResizeHandle, usePaneWidth } from "@/frontend/components/ui/resize-handle";
import { FileTree } from "./file-tree";
import { useFileTreeDrawer, useSpaceTree } from "./file-tree-context";
import { mentionInChat } from "./mention-bridge";

const PUSH_VAR = "--lh-left-dock-push";
const DRAWER_WIDTH: PaneBounds = { initial: 320, min: 260, max: 560 };

/**
 * Global left-docked Quick File Tree drawer (toggled from the top bar's "Files"
 * word or ⌘B). Portals to `document.body` like TeacherPanel and PluginWindow so
 * stacking order stays consistent, and shares the active space's tree read.
 */
export function FileTreeDrawer() {
	const drawer = useFileTreeDrawer();
	const presence = usePresence(drawer?.open ?? false);
	if (!drawer || !presence.mounted) return null;
	return createPortal(<DrawerBody state={presence.state} onClose={() => drawer.setOpen(false)} />, document.body);
}

function DrawerBody({ state, onClose }: { state: "open" | "closed"; onClose: () => void }) {
	const { spaces, active, setActive } = useSpaces();
	const { pathname } = useLocation();
	const navigate = useNavigate();
	const openSpaces = useMemo(() => spaces.filter((s) => !s.closed), [spaces]);
	const [pickedSpace, setPickedSpace] = useState<string | null>(() => active ?? openSpaces[0]?.id ?? null);
	const spaceId = pickedSpace && openSpaces.some((s) => s.id === pickedSpace) ? pickedSpace : active ?? openSpaces[0]?.id ?? null;

	useEffect(() => {
		if (active) setPickedSpace(active);
	}, [active]);

	const { tree, loading } = useSpaceTree(spaceId);
	const [selected, setSelected] = useState<TreeNode | null>(null);

	useEffect(() => {
		setSelected(null);
	}, [spaceId]);

	useEffect(() => {
		if (state !== "open") return;
		const onKey = (e: KeyboardEvent) => {
			if (e.key !== "Escape" || e.defaultPrevented || sessionFindHasForegroundLayer(document)) return;
			e.preventDefault();
			e.stopPropagation();
			onClose();
		};
		document.addEventListener("keydown", onKey);
		return () => document.removeEventListener("keydown", onKey);
	}, [state, onClose]);

	const [wanted, setWanted] = usePaneWidth("file-tree", DRAWER_WIDTH);
	const [{ width, whole }, setLayout] = useState({ width: wanted, whole: false });

	useLayoutEffect(() => {
		const measure = () => {
			const room = window.innerWidth - stripWidth();
			const rightPush = readDockPush("--lh-dock-push");
			const page = (document.querySelector("main")?.getBoundingClientRect().width ?? window.innerWidth) - stripWidth() - rightPush;
			const layout = panelLayout(room, page, wanted, DRAWER_WIDTH.min);
			const isWhole = layout.width >= room;
			setLayout({ width: layout.width, whole: isWhole });
			const isOpen = state === "open";
			document.documentElement.style.setProperty(PUSH_VAR, `${isOpen ? layout.push : 0}px`);
		};
		measure();
		const observer = new ResizeObserver(measure);
		observer.observe(document.documentElement);
		observeBar(observer);
		return () => observer.disconnect();
	}, [wanted, state]);

	useEffect(() => () => void document.documentElement.style.removeProperty(PUSH_VAR), []);

	const selectedKey = selected ? treeNodeKey(selected) : null;
	const selectedFullPath = selected
		? selected.kind === "file" && selected.fullPath
			? selected.fullPath
			: fullPathFor(tree?.linkedRoot ?? null, selected.relPath)
		: null;
	const desktop = typeof window !== "undefined" ? window.lh : undefined;

	return (
		<BarWindow
			left={0}
			width={width}
			height={null}
			state={state}
			data-testid="file-tree-drawer"
			aria-label="File tree"
		>
			{!whole && <ResizeHandle side="right" paneKey="file-tree" width={width} bounds={DRAWER_WIDTH} onWidth={setWanted} label="Resize file tree" />}

			<div className="flex shrink-0 items-center justify-between gap-2 bg-bar px-3.5 py-2.5 text-bar-ink">
				<div className="flex min-w-0 items-center gap-2">
					<PixelIcon name="tree" size={11} className="text-bar-ink" />
					<span className="text-item font-medium text-bar-ink">Files</span>
				</div>
				<div className="flex items-center gap-1">
					{spaceId && pathname !== "/space/files" && (
						<button
							type="button"
							data-testid="drawer-open-files-tab"
							onClick={() => {
								setActive(spaceId);
								void navigate("/space/files");
								onClose();
							}}
							className="lh-press px-2 py-1 text-ui text-bar-ink hover:bg-bar-ink/10"
						>
							Full view
						</button>
					)}
					<button
						type="button"
						data-testid="file-tree-drawer-close"
						aria-label="Close file tree"
						onClick={onClose}
						className="lh-press flex size-7 items-center justify-center text-bar-ink hover:bg-bar-ink/10"
					>
						<PixelIcon name="close" size={9} />
					</button>
				</div>
			</div>

			{openSpaces.length > 1 && (
				<div className="shrink-0 px-3 pt-2.5">
					<select
						data-testid="drawer-space-select"
						aria-label="Space"
						value={spaceId ?? ""}
						onChange={(e) => setPickedSpace(e.target.value)}
						className={`${SELECT} w-full`}
					>
						{openSpaces.map((s) => (
							<option key={s.id} value={s.id}>
								{s.name}
							</option>
						))}
					</select>
				</div>
			)}

			<div className="flex min-h-0 flex-1 flex-col px-3 py-2.5">
				{spaceId ? (
					<FileTree
						spaceId={spaceId}
						tree={tree}
						loading={loading}
						selectedKey={selectedKey}
						onSelectNode={setSelected}
						showFilter
					/>
				) : (
					<p className="px-1 py-3 text-ui text-ink-2">Create a space to browse its files here.</p>
				)}
			</div>

			{selected && selectedFullPath && (
				<div data-testid="drawer-quick-bar" className="flex shrink-0 flex-col gap-2 lh-well px-3 py-2.5">
					<p className="truncate font-mono text-sm text-ink" title={selected.relPath}>
						{selected.relPath}
					</p>
					<div className="flex flex-wrap items-center gap-1.5">
						<CopyButton text={selected.name} data-testid="drawer-copy-name" className={SMALL_BTN}>
							Name
						</CopyButton>
						<CopyButton text={selectedFullPath} data-testid="drawer-copy-path" className={SMALL_BTN}>
							Path
						</CopyButton>
						<button
							type="button"
							data-testid="drawer-mention"
							onClick={() => mentionInChat(selected.relPath, (to) => void navigate(to))}
							className={SMALL_BTN}
						>
							Mention
						</button>
						{desktop?.openPath && (
							<button type="button" onClick={() => void desktop.openPath?.(selectedFullPath)} className={SMALL_BTN}>
								Open
							</button>
						)}
					</div>
				</div>
			)}
		</BarWindow>
	);
}
