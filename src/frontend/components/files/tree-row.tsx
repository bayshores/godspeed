import { memo, useCallback, useEffect, useRef, useState } from "react";
import { canDropInto, fullPathFor, isImeComposing, isNewFolderFile, type FlatTreeRow, type TreeNode } from "@/shared/core";
import { copyText } from "@/frontend/components/copy-button";
import { useMinute } from "@/frontend/components/countdown";
import { MENU_ITEM, MenuShell } from "@/frontend/components/menu-shell";
import { chip } from "@/frontend/components/ui/chip";
import { PixelIcon } from "@/frontend/components/ui/pixel-icon";
import { useMenuDismiss } from "@/frontend/components/use-menu-dismiss";
import { cn } from "@/frontend/lib/utils";
import { fileBrowserName, fileType, kindTitle } from "./files-model";

export interface TreeRowActions {
	linkedRoot: string | null;
	onSelect: (row: FlatTreeRow) => void;
	onToggleDir: (relPath: string) => void;
	onMention: (relPath: string) => void;
	onOpenFile: (node: TreeNode) => void;
	onShowInFolder: (node: TreeNode) => void;
	onStartRename: (relPath: string) => void;
	onCommitRename: (fromRel: string, nextName: string) => void;
	onCancelRename: () => void;
	onStartNewFolder: (parentRel: string) => void;
	onDropMove: (fromRel: string, targetDirRel: string) => void;
	onDropExternal: (targetDirRel: string, files: File[]) => void;
	onMoveKind?: (fileId: string, kind: "study" | "info") => void;
	onRequestTrash: (node: TreeNode) => void;
	onRequestRemoveCopied?: (fileId: string) => void;
	onCopiedNotice: (what: string) => void;
}

export const TREE_DRAG_MIME = "application/x-godspeed-tree-path";

/** Quick icon button in a tree row's hover/focus action strip. */
function QuickIconButton({
	label,
	testid,
	icon,
	active,
	onClick,
}: {
	label: string;
	testid: string;
	icon: "copy" | "mention" | "check";
	active?: boolean;
	onClick: () => void;
}) {
	return (
		<button
			type="button"
			data-testid={testid}
			aria-label={label}
			title={label}
			onClick={(e) => {
				e.stopPropagation();
				onClick();
			}}
			className={cn(
				"lh-press flex size-6 shrink-0 items-center justify-center lh-notch transition-colors duration-(--lh-dur-fast) ease-(--lh-ease-out)",
				active ? "bg-ans-right text-background" : "text-ink-2 hover:bg-tone hover:text-ink",
			)}
		>
			<PixelIcon name={active ? "check" : icon} size={10} />
		</button>
	);
}

/** Inline input for renaming an existing file or folder, pre-selecting the stem before its extension. */
function InlineRenameInput({
	initial,
	isDir,
	onCommit,
	onCancel,
}: {
	initial: string;
	isDir: boolean;
	onCommit: (next: string) => void;
	onCancel: () => void;
}) {
	const [value, setValue] = useState(initial);
	const inputRef = useRef<HTMLInputElement>(null);
	const committed = useRef(false);

	useEffect(() => {
		const el = inputRef.current;
		if (!el) return;
		el.focus();
		const dot = isDir ? -1 : initial.lastIndexOf(".");
		el.setSelectionRange(0, dot > 0 ? dot : initial.length);
	}, [initial, isDir]);

	const finish = (save: boolean) => {
		if (committed.current) return;
		committed.current = true;
		const trimmed = value.trim();
		if (save && trimmed && trimmed !== initial) onCommit(trimmed);
		else onCancel();
	};

	return (
		<input
			ref={inputRef}
			type="text"
			data-testid="tree-rename-input"
			aria-label="New name"
			value={value}
			onChange={(e) => setValue(e.target.value)}
			onClick={(e) => e.stopPropagation()}
			onBlur={() => finish(true)}
			onKeyDown={(e) => {
				if (isImeComposing(e)) return;
				e.stopPropagation();
				if (e.key === "Enter") {
					e.preventDefault();
					finish(true);
				} else if (e.key === "Escape") {
					e.preventDefault();
					finish(false);
				}
			}}
			className="h-7 min-w-0 flex-1 lh-well lh-notch px-2 text-ui text-ink"
		/>
	);
}

export const TreeRow = memo(function TreeRow({
	row,
	selected,
	activeBranch,
	renaming,
	disabled,
	actions,
}: {
	row: FlatTreeRow;
	selected: boolean;
	activeBranch: ReadonlySet<string>;
	renaming: boolean;
	disabled: boolean;
	actions: TreeRowActions;
}) {
	const { node, depth, expanded, ancestors } = row;
	const isDir = node.kind === "dir";
	const isCopied = node.kind === "file" && !!node.copied;
	const canEdit = !isCopied && !!actions.linkedRoot;
	const minute = useMinute();
	const [menuOpen, setMenuOpen] = useState(false);
	const [copiedWhat, setCopiedWhat] = useState<"path" | "name" | null>(null);
	const [dragOver, setDragOver] = useState(false);
	const anchorRef = useRef<HTMLButtonElement>(null);
	const copyTimer = useRef<number | undefined>(undefined);
	const expandTimer = useRef<number | undefined>(undefined);

	useEffect(
		() => () => {
			window.clearTimeout(copyTimer.current);
			window.clearTimeout(expandTimer.current);
		},
		[],
	);

	const closeMenu = useCallback(() => setMenuOpen(false), []);
	useMenuDismiss(menuOpen, closeMenu, anchorRef);

	const fullPath = node.kind === "file" && node.fullPath ? node.fullPath : fullPathFor(actions.linkedRoot, node.relPath);
	const doCopy = useCallback(
		(kind: "name" | "rel" | "full") => {
			const text = kind === "name" ? node.name : kind === "rel" ? node.relPath : fullPath;
			const label = kind === "name" ? "file name" : kind === "rel" ? "relative path" : "full path";
			void copyText(text).then((ok) => {
				if (!ok) return;
				setCopiedWhat(kind === "name" ? "name" : "path");
				actions.onCopiedNotice(`Copied ${label}`);
				window.clearTimeout(copyTimer.current);
				copyTimer.current = window.setTimeout(() => setCopiedWhat(null), 1500);
			});
		},
		[node.name, node.relPath, fullPath, actions],
	);

	const pick = (act: () => void) => () => {
		setMenuOpen(false);
		act();
	};

	const targetDirForDrop = isDir ? node.relPath : row.parentPath;
	const desktop = typeof window !== "undefined" ? window.lh : undefined;
	const ext = !isDir ? fileType(node.name) : "";
	const dimmed = !isDir && !node.supported;

	return (
		<li
			role="treeitem"
			aria-expanded={isDir ? expanded : undefined}
			aria-selected={selected}
			data-testid={`tree-row-${node.relPath}`}
			data-selected={selected || undefined}
			data-drop-target={dragOver || undefined}
			draggable={canEdit && !renaming && !disabled}
			onDragStart={(e) => {
				if (!canEdit || renaming) return;
				e.dataTransfer.setData(TREE_DRAG_MIME, node.relPath);
				e.dataTransfer.setData("text/plain", fullPath);
				e.dataTransfer.effectAllowed = "move";
			}}
			onDragOver={(e) => {
				if (!canEdit || disabled) return;
				const types = Array.from(e.dataTransfer.types);
				const internal = types.includes(TREE_DRAG_MIME);
				const external = types.includes("Files");
				if (!internal && !external) return;
				e.preventDefault();
				e.stopPropagation();
				e.dataTransfer.dropEffect = internal ? "move" : "copy";
				if (!dragOver) setDragOver(true);
				if (isDir && !expanded && expandTimer.current === undefined) {
					expandTimer.current = window.setTimeout(() => {
						expandTimer.current = undefined;
						actions.onToggleDir(node.relPath);
					}, 550);
				}
			}}
			onDragLeave={(e) => {
				if (e.relatedTarget instanceof Node && e.currentTarget.contains(e.relatedTarget)) return;
				setDragOver(false);
				window.clearTimeout(expandTimer.current);
				expandTimer.current = undefined;
			}}
			onDrop={(e) => {
				e.preventDefault();
				e.stopPropagation();
				setDragOver(false);
				window.clearTimeout(expandTimer.current);
				expandTimer.current = undefined;
				if (!canEdit || disabled) return;
				const moved = e.dataTransfer.getData(TREE_DRAG_MIME);
				if (moved) {
					if (canDropInto(moved, targetDirForDrop)) actions.onDropMove(moved, targetDirForDrop);
					return;
				}
				const dropped = Array.from(e.dataTransfer.files);
				if (dropped.length > 0) actions.onDropExternal(targetDirForDrop, dropped);
			}}
			className={cn(
				"group relative flex min-h-8 items-center gap-1 pr-1.5 pl-1 lh-notch transition-colors duration-(--lh-dur-fast) ease-(--lh-ease-out)",
				selected ? "bg-highlight text-ink" : cn("hover:bg-(--lh-well)", menuOpen && "bg-(--lh-well)"),
				dragOver && "outline-2 outline-(--lh-spot) -outline-offset-2 bg-(--lh-well)",
			)}
		>
			{/* Crisp vertical indent guides; ancestor guides of the selected row light up in the space's accent ink. */}
			{depth > 0 && (
				<span aria-hidden className="flex shrink-0 self-stretch">
					{Array.from({ length: depth }, (_, i) => {
						const ancestor = ancestors[i];
						const lit = ancestor !== undefined && activeBranch.has(ancestor);
						return (
							<span key={i} className="relative flex w-4 shrink-0 self-stretch justify-center">
								<span
									className={cn(
										"h-full w-0.5 transition-colors duration-(--lh-dur) ease-(--lh-ease-out)",
										lit ? "bg-(--lh-spot)" : "bg-border/60",
									)}
								/>
							</span>
						);
					})}
				</span>
			)}

			{renaming ? (
				<div className="flex min-w-0 flex-1 items-center gap-1.5 py-0.5 pl-1">
					<PixelIcon name={isDir ? (expanded ? "folder-open" : "folder") : "file"} size={12} className="text-ink-2" />
					<InlineRenameInput
						initial={node.name}
						isDir={isDir}
						onCommit={(next) => actions.onCommitRename(node.relPath, next)}
						onCancel={actions.onCancelRename}
					/>
				</div>
			) : (
				<button
					type="button"
					data-testid={`tree-select-${node.relPath}`}
					onClick={() => {
						actions.onSelect(row);
						if (isDir) actions.onToggleDir(node.relPath);
					}}
					className="flex min-w-0 flex-1 items-center gap-2 py-1 text-left outline-none"
				>
					{isDir ? (
						<PixelIcon
							name="chevron"
							size={9}
							className={cn("text-ink-2 transition-transform duration-(--lh-dur) ease-(--lh-ease-out)", expanded && "rotate-90")}
						/>
					) : (
						<span className="w-[9px] shrink-0" aria-hidden />
					)}

					{isDir ? (
						<PixelIcon
							name={expanded ? "folder-open" : "folder"}
							size={12}
							className={cn("shrink-0 transition-colors duration-(--lh-dur-fast)", selected ? "text-ink" : "text-(--lh-spot)")}
						/>
					) : (
						<span
							aria-hidden
							className={cn(
								"flex h-5 min-w-8 shrink-0 items-center justify-center px-1 lh-notch font-mono text-sm leading-none",
								!node.supported
									? "lh-well text-ink-2 opacity-70"
									: node.spaceKind === "study"
										? "bg-ink text-(--background)"
										: "lh-well text-ink",
							)}
						>
							{ext || "TXT"}
						</span>
					)}

					<span
						title={node.relPath}
						className={cn(
							"min-w-0 flex-1 truncate text-ui",
							isDir ? "font-medium text-ink" : dimmed ? "text-ink-2" : "text-ink",
						)}
					>
						{node.name}
					</span>

					{!isDir && minute !== null && node.addedAt && isNewFolderFile({ foundByScan: node.foundByScan, addedAt: node.addedAt }, minute) && (
						<span className={chip(selected ? "well" : "lit", "tag")}>New</span>
					)}
					{!isDir && node.status === "extracting" && (
						<span className="size-2 shrink-0 bg-(--lh-spot)" title="Building facts" aria-label="Building facts" />
					)}
					{!isDir && node.status === "failed" && (
						<span className="size-2 shrink-0 bg-ans-wrong" title="Failed" aria-label="Failed" />
					)}
				</button>
			)}

			{!renaming && (
				<div className={cn("flex shrink-0 items-center gap-0.5", selected || menuOpen ? "opacity-100" : "opacity-0 group-hover:opacity-100 group-focus-within:opacity-100")}>
					<QuickIconButton
						label={`Copy path of ${node.name}`}
						testid={`tree-copy-path-${node.relPath}`}
						icon="copy"
						active={copiedWhat === "path"}
						onClick={() => doCopy("full")}
					/>
					<QuickIconButton
						label={`Mention ${node.name} in chat`}
						testid={`tree-mention-${node.relPath}`}
						icon="mention"
						onClick={() => actions.onMention(node.relPath)}
					/>
					<button
						ref={anchorRef}
						type="button"
						aria-label={`More for ${node.name}`}
						aria-haspopup="menu"
						aria-expanded={menuOpen}
						data-testid={`tree-menu-${node.relPath}`}
						disabled={disabled}
						onClick={(e) => {
							e.stopPropagation();
							setMenuOpen((o) => !o);
						}}
						title="More"
						className="lh-press flex size-6 shrink-0 items-center justify-center lh-notch text-ink-2 hover:bg-tone hover:text-ink aria-expanded:bg-tone aria-expanded:text-ink"
					>
						<PixelIcon name="more" size={3} />
					</button>
				</div>
			)}

			<MenuShell
				open={menuOpen}
				anchorRef={anchorRef}
				testid={`tree-menu-body-${node.relPath}`}
				preferredSide="down"
				align="right"
				menuClass="lh-popup flex w-[240px] flex-col p-1.5"
			>
				<button role="menuitem" type="button" data-testid={`tree-copy-name-${node.relPath}`} onClick={pick(() => doCopy("name"))} className={MENU_ITEM}>
					Copy file name
				</button>
				{!isCopied && (
					<button role="menuitem" type="button" data-testid={`tree-copy-rel-${node.relPath}`} onClick={pick(() => doCopy("rel"))} className={MENU_ITEM}>
						Copy relative path
					</button>
				)}
				<button role="menuitem" type="button" data-testid={`tree-copy-full-${node.relPath}`} onClick={pick(() => doCopy("full"))} className={MENU_ITEM}>
					Copy full path
				</button>
				<button role="menuitem" type="button" data-testid={`tree-menu-mention-${node.relPath}`} onClick={pick(() => actions.onMention(node.relPath))} className={MENU_ITEM}>
					Mention in chat
				</button>
				<span className="h-1.5" aria-hidden />
				{desktop?.openPath && (
					<button role="menuitem" type="button" data-testid={`tree-open-${node.relPath}`} onClick={pick(() => actions.onOpenFile(node))} className={MENU_ITEM}>
						Open
					</button>
				)}
				{desktop?.showInFolder && (
					<button role="menuitem" type="button" data-testid={`tree-show-${node.relPath}`} onClick={pick(() => actions.onShowInFolder(node))} className={MENU_ITEM}>
						Show in {fileBrowserName(desktop.platform)}
					</button>
				)}
				{canEdit && (
					<>
						<span className="h-1.5" aria-hidden />
						{isDir && (
							<button role="menuitem" type="button" data-testid={`tree-new-folder-${node.relPath}`} onClick={pick(() => actions.onStartNewFolder(node.relPath))} className={MENU_ITEM}>
								New folder inside
							</button>
						)}
						<button role="menuitem" type="button" data-testid={`tree-rename-${node.relPath}`} onClick={pick(() => actions.onStartRename(node.relPath))} className={MENU_ITEM}>
							Rename
						</button>
					</>
				)}
				{!isDir && node.fileId && node.spaceKind && actions.onMoveKind && (
					<button
						role="menuitem"
						type="button"
						data-testid={`tree-kind-${node.relPath}`}
						onClick={pick(() => actions.onMoveKind!(node.fileId!, node.spaceKind === "study" ? "info" : "study"))}
						className={MENU_ITEM}
					>
						Move to {kindTitle(node.spaceKind === "study" ? "info" : "study")}
					</button>
				)}
				{canEdit && (
					<>
						<span className="h-1.5" aria-hidden />
						<button
							role="menuitem"
							type="button"
							data-testid={`tree-trash-${node.relPath}`}
							onClick={pick(() => actions.onRequestTrash(node))}
							className={cn(MENU_ITEM, "text-ans-wrong")}
						>
							Move to Trash
						</button>
					</>
				)}
				{isCopied && node.fileId && actions.onRequestRemoveCopied && (
					<>
						<span className="h-1.5" aria-hidden />
						<button
							role="menuitem"
							type="button"
							data-testid={`tree-remove-${node.fileId}`}
							onClick={pick(() => actions.onRequestRemoveCopied!(node.fileId!))}
							className={cn(MENU_ITEM, "text-ans-wrong")}
						>
							Remove
						</button>
					</>
				)}
			</MenuShell>
		</li>
	);
});
