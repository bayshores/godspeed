import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { useNavigate } from "react-router";
import {
	allDirPaths,
	canDropInto,
	flattenVisibleTree,
	folderName,
	fullPathFor,
	isImeComposing,
	joinTreePath,
	parentOfPath,
	type SpaceTreeResponse,
	type TreeNode,
} from "@/shared/core";
import { copyText } from "@/frontend/components/copy-button";
import { ErrorLine } from "@/frontend/components/error-line";
import { LoadingLine } from "@/frontend/components/loading";
import { PixelIcon } from "@/frontend/components/ui/pixel-icon";
import { useGuardedAction } from "@/frontend/components/use-guarded-action";
import { readStorage, writeStorage } from "@/frontend/lib/storage";
import { cn } from "@/frontend/lib/utils";
import { ConfirmDialog } from "./confirm-dialog";
import { mentionInChat } from "./mention-bridge";
import { createTreeFolder, moveTreeEntry, trashTreeEntry, uploadToTreeFolder } from "./space-tree-api";
import { TREE_DRAG_MIME, TreeRow, type TreeRowActions } from "./tree-row";

const expandedKey = (spaceId: string) => `lh:tree-open:${spaceId}`;

function readExpanded(spaceId: string): Set<string> {
	try {
		const raw: unknown = JSON.parse(readStorage(expandedKey(spaceId)) ?? "[]");
		return new Set(Array.isArray(raw) ? raw.filter((s): s is string => typeof s === "string") : []);
	} catch {
		return new Set();
	}
}

/** Inline row for creating a brand-new subfolder inside `parentRel`. */
function NewFolderRow({
	parentRel,
	depth,
	onCommit,
	onCancel,
}: {
	parentRel: string;
	depth: number;
	onCommit: (parentRel: string, name: string) => void;
	onCancel: () => void;
}) {
	const [name, setName] = useState("");
	const inputRef = useRef<HTMLInputElement>(null);
	const done = useRef(false);

	useEffect(() => {
		inputRef.current?.focus();
	}, []);

	const finish = (save: boolean) => {
		if (done.current) return;
		done.current = true;
		const trimmed = name.trim();
		if (save && trimmed) onCommit(parentRel, trimmed);
		else onCancel();
	};

	return (
		<li className="flex items-center gap-2 py-1 pr-1.5 pl-2" style={{ paddingLeft: `${depth * 16 + 8}px` }}>
			<PixelIcon name="folder-plus" size={12} className="shrink-0 text-(--lh-spot)" />
			<input
				ref={inputRef}
				type="text"
				data-testid="tree-new-folder-input"
				aria-label="New folder name"
				placeholder="Folder name"
				value={name}
				onChange={(e) => setName(e.target.value)}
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
				className="h-7 min-w-0 flex-1 lh-well lh-notch px-2 text-ui text-ink placeholder:text-ink-3"
			/>
		</li>
	);
}

/**
 * Interactive, live-synced folder tree shared by the Files tab split view and
 * the Quick File Tree drawer. Supports keyboard navigation (arrows, Enter, F2,
 * Cmd+C), inline new-folder & rename, drag-and-drop reparenting, Finder drops
 * into folders, safe Move to Trash, quick copy-path/name and Mention in chat.
 */
export function FileTree({
	spaceId,
	tree,
	loading,
	selectedKey,
	onSelectNode,
	filterQuery = "",
	showFilter = false,
	onMoveKind,
	onRemoveCopied,
	className,
}: {
	spaceId: string;
	tree: SpaceTreeResponse | null;
	loading: boolean;
	selectedKey: string | null;
	onSelectNode: (node: TreeNode | null) => void;
	/** Controlled filter (Files tab uses the top bar's Find). */
	filterQuery?: string;
	/** Render a compact inline filter field (used in the Quick Drawer). */
	showFilter?: boolean;
	onMoveKind?: (fileId: string, kind: "study" | "info") => void;
	onRemoveCopied?: (fileId: string) => void;
	className?: string;
}) {
	const navigate = useNavigate();
	const [localFilter, setLocalFilter] = useState("");
	const query = showFilter ? localFilter : filterQuery;
	const [expanded, setExpanded] = useState<Set<string>>(() => readExpanded(spaceId));
	const [renaming, setRenaming] = useState<string | null>(null);
	const [creatingIn, setCreatingIn] = useState<string | null>(null);
	const [trashTarget, setTrashTarget] = useState<TreeNode | null>(null);
	const mutation = useGuardedAction();
	const { busy, error, setError, run: runMutation } = mutation;
	const [copiedToast, setCopiedToast] = useState<string | null>(null);
	const [rootDrop, setRootDrop] = useState(false);
	const toastTimer = useRef<number | undefined>(undefined);

	useEffect(() => {
		setExpanded(readExpanded(spaceId));
		setRenaming(null);
		setCreatingIn(null);
		setError(null);
	}, [spaceId, setError]);

	useEffect(() => () => window.clearTimeout(toastTimer.current), []);

	const saveExpanded = useCallback(
		(next: Set<string>) => {
			setExpanded(next);
			writeStorage(expandedKey(spaceId), JSON.stringify([...next]));
		},
		[spaceId],
	);

	const toggleDir = useCallback(
		(relPath: string) => {
			const next = new Set(expanded);
			if (!next.delete(relPath)) next.add(relPath);
			saveExpanded(next);
		},
		[expanded, saveExpanded],
	);

	const expandDir = useCallback(
		(relPath: string) => {
			if (!relPath || expanded.has(relPath)) return;
			const next = new Set(expanded);
			next.add(relPath);
			saveExpanded(next);
		},
		[expanded, saveExpanded],
	);

	const showCopied = useCallback((label: string) => {
		setCopiedToast(label);
		window.clearTimeout(toastTimer.current);
		toastTimer.current = window.setTimeout(() => setCopiedToast(null), 1600);
	}, []);

	const linkedRows = useMemo(() => flattenVisibleTree(tree?.tree ?? [], expanded, query), [tree?.tree, expanded, query]);
	const copiedRows = useMemo(() => flattenVisibleTree(tree?.copiedFiles ?? [], expanded, query), [tree?.copiedFiles, expanded, query]);
	const allRows = useMemo(() => [...linkedRows, ...copiedRows], [linkedRows, copiedRows]);

	const selectedRow = useMemo(() => allRows.find((r) => r.key === selectedKey) ?? null, [allRows, selectedKey]);
	const activeBranch = useMemo(() => {
		const set = new Set<string>();
		if (!selectedRow) return set;
		for (const a of selectedRow.ancestors) set.add(a);
		if (selectedRow.node.kind === "dir") set.add(selectedRow.node.relPath);
		return set;
	}, [selectedRow]);

	const allDirs = useMemo(() => allDirPaths(tree?.tree ?? []), [tree?.tree]);
	const anyExpanded = allDirs.some((d) => expanded.has(d));

	const onCommitNewFolder = useCallback(
		(parentRel: string, name: string) => {
			setCreatingIn(null);
			void runMutation(async () => {
				const err = await createTreeFolder(spaceId, parentRel, name);
				if (!err && parentRel) expandDir(parentRel);
				return err;
			});
		},
		[spaceId, runMutation, expandDir],
	);

	const onCommitRename = useCallback(
		(fromRel: string, nextName: string) => {
			setRenaming(null);
			const destRel = joinTreePath(parentOfPath(fromRel), nextName);
			void runMutation(() => moveTreeEntry(spaceId, fromRel, destRel));
		},
		[spaceId, runMutation],
	);

	const onDropMove = useCallback(
		(fromRel: string, targetDirRel: string) => {
			const baseName = fromRel.split("/").pop() ?? fromRel;
			const toRel = joinTreePath(targetDirRel, baseName);
			void runMutation(async () => {
				const err = await moveTreeEntry(spaceId, fromRel, toRel);
				if (!err && targetDirRel) expandDir(targetDirRel);
				return err;
			});
		},
		[spaceId, runMutation, expandDir],
	);

	const onDropExternal = useCallback(
		(targetDirRel: string, files: File[]) => {
			void runMutation(async () => {
				const err = await uploadToTreeFolder(spaceId, targetDirRel, files);
				if (!err && targetDirRel) expandDir(targetDirRel);
				return err;
			});
		},
		[spaceId, runMutation, expandDir],
	);

	const actions = useMemo<TreeRowActions>(
		() => ({
			linkedRoot: tree?.linkedRoot ?? null,
			onSelect: (row) => onSelectNode(row.node),
			onToggleDir: toggleDir,
			onMention: (relPath) => mentionInChat(relPath, (to) => void navigate(to)),
			onOpenFile: (node) => {
				const target = node.kind === "file" && node.fullPath ? node.fullPath : fullPathFor(tree?.linkedRoot ?? null, node.relPath);
				void window.lh?.openPath?.(target);
			},
			onShowInFolder: (node) => {
				const target = node.kind === "file" && node.fullPath ? node.fullPath : fullPathFor(tree?.linkedRoot ?? null, node.relPath);
				void window.lh?.showInFolder?.(target);
			},
			onStartRename: (relPath) => setRenaming(relPath),
			onCommitRename,
			onCancelRename: () => setRenaming(null),
			onStartNewFolder: (parentRel) => {
				if (parentRel) expandDir(parentRel);
				setCreatingIn(parentRel);
			},
			onDropMove,
			onDropExternal,
			...(onMoveKind ? { onMoveKind } : {}),
			onRequestTrash: (node) => setTrashTarget(node),
			...(onRemoveCopied ? { onRequestRemoveCopied: onRemoveCopied } : {}),
			onCopiedNotice: showCopied,
		}),
		[tree?.linkedRoot, onSelectNode, toggleDir, navigate, onCommitRename, onDropMove, onDropExternal, onMoveKind, onRemoveCopied, showCopied, expandDir],
	);

	const onTreeKeyDown = (e: React.KeyboardEvent<HTMLDivElement>) => {
		if (isImeComposing(e)) return;
		if (renaming !== null || creatingIn !== null) return;
		if (e.target instanceof HTMLInputElement || e.target instanceof HTMLTextAreaElement) return;
		if (allRows.length === 0) return;

		const idx = allRows.findIndex((r) => r.key === selectedKey);
		const current = idx >= 0 ? allRows[idx]! : null;

		if (e.key === "ArrowDown") {
			e.preventDefault();
			const next = allRows[Math.min(allRows.length - 1, idx + 1)];
			if (next) onSelectNode(next.node);
		} else if (e.key === "ArrowUp") {
			e.preventDefault();
			const prev = allRows[Math.max(0, idx <= 0 ? 0 : idx - 1)];
			if (prev) onSelectNode(prev.node);
		} else if (e.key === "ArrowRight" && current?.node.kind === "dir") {
			e.preventDefault();
			if (!current.expanded) toggleDir(current.node.relPath);
			else if (allRows[idx + 1] && allRows[idx + 1]!.parentPath === current.node.relPath) onSelectNode(allRows[idx + 1]!.node);
		} else if (e.key === "ArrowLeft" && current) {
			e.preventDefault();
			if (current.node.kind === "dir" && current.expanded) toggleDir(current.node.relPath);
			else if (current.parentPath) {
				const parent = allRows.find((r) => r.node.kind === "dir" && r.node.relPath === current.parentPath);
				if (parent) onSelectNode(parent.node);
			}
		} else if (e.key === "Enter" && current) {
			e.preventDefault();
			if (current.node.kind === "dir") toggleDir(current.node.relPath);
			else onSelectNode(current.node);
		} else if (e.key === "F2" && current && tree?.linkedRoot && !(current.node.kind === "file" && current.node.copied)) {
			e.preventDefault();
			setRenaming(current.node.relPath);
		} else if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === "c" && current) {
			e.preventDefault();
			const target = current.node.kind === "file" && current.node.fullPath ? current.node.fullPath : fullPathFor(tree?.linkedRoot ?? null, current.node.relPath);
			void copyText(target).then((ok) => {
				if (ok) showCopied("Copied full path");
			});
		}
	};

	const rootName = tree?.linkedRoot ? folderName(tree.linkedRoot) : null;
	const newFolderParent = selectedRow && !(selectedRow.node.kind === "file" && selectedRow.node.copied)
		? selectedRow.node.kind === "dir"
			? selectedRow.node.relPath
			: selectedRow.parentPath
		: "";

	const trashConfirm = useMemo(() => {
		if (!trashTarget) return null;
		const isDir = trashTarget.kind === "dir";
		return {
			title: `Move ${trashTarget.name} to Trash?`,
			body: isDir
				? `This folder and everything inside it move to your Trash, and any tracked study files inside leave this space. You can restore them from Trash later.`
				: `This file moves to your Trash${trashTarget.supported ? " and leaves this space along with its facts" : ""}. You can restore it from Trash later.`,
			action: "Move to Trash",
			danger: true,
		};
	}, [trashTarget]);

	const confirmTrash = () => {
		const target = trashTarget;
		setTrashTarget(null);
		if (!target) return;
		void runMutation(async () => {
			const err = await trashTreeEntry(spaceId, target.relPath);
			if (!err && selectedRow?.node.relPath === target.relPath) onSelectNode(null);
			return err;
		});
	};

	return (
		<div
			data-testid="file-tree"
			tabIndex={0}
			onKeyDown={onTreeKeyDown}
			className={cn("flex min-h-0 flex-1 flex-col gap-2 outline-none", className)}
		>
			{showFilter && (
				<div className="relative flex items-center">
					<input
						type="text"
						data-testid="tree-filter-input"
						aria-label="Filter files"
						placeholder="Filter files…"
						value={localFilter}
						onChange={(e) => setLocalFilter(e.target.value)}
						className="h-9 w-full lh-well lh-notch pr-8 pl-3 text-ui text-ink placeholder:text-ink-3"
					/>
					{localFilter && (
						<button
							type="button"
							aria-label="Clear filter"
							onClick={() => setLocalFilter("")}
							className="lh-press absolute right-1.5 flex size-6 items-center justify-center text-ink-2 hover:text-ink"
						>
							<PixelIcon name="close" size={9} />
						</button>
					)}
				</div>
			)}

			{tree?.linkedRoot && (
				<div
					data-testid="tree-root-bar"
					onDragOver={(e) => {
						const types = Array.from(e.dataTransfer.types);
						if (!types.includes(TREE_DRAG_MIME) && !types.includes("Files")) return;
						e.preventDefault();
						e.stopPropagation();
						setRootDrop(true);
					}}
					onDragLeave={() => setRootDrop(false)}
					onDrop={(e) => {
						e.preventDefault();
						e.stopPropagation();
						setRootDrop(false);
						const moved = e.dataTransfer.getData(TREE_DRAG_MIME);
						if (moved && canDropInto(moved, "")) {
							onDropMove(moved, "");
							return;
						}
						const dropped = Array.from(e.dataTransfer.files);
						if (dropped.length > 0) onDropExternal("", dropped);
					}}
					className={cn(
						"flex items-center gap-2 px-1.5 py-1 lh-notch transition-colors duration-(--lh-dur-fast)",
						rootDrop && "outline-2 outline-(--lh-spot) bg-(--lh-well)",
					)}
				>
					<span aria-hidden className="size-2 shrink-0 bg-ans-right" title="Live watching linked folder" />
					<button
						type="button"
						data-testid="tree-root-select"
						onClick={() => onSelectNode(null)}
						title={tree.linkedRoot}
						className="lh-press min-w-0 flex-1 truncate text-left text-ui font-medium text-ink"
					>
						{rootName}
					</button>
					<button
						type="button"
						data-testid="tree-new-folder"
						aria-label="New folder"
						title="New folder"
						disabled={busy}
						onClick={() => {
							if (newFolderParent) expandDir(newFolderParent);
							setCreatingIn(newFolderParent);
						}}
						className="lh-press flex size-7 shrink-0 items-center justify-center lh-notch text-ink-2 hover:bg-tone hover:text-ink"
					>
						<PixelIcon name="folder-plus" size={11} />
					</button>
					{allDirs.length > 0 && (
						<button
							type="button"
							data-testid="tree-toggle-all"
							aria-label={anyExpanded ? "Collapse all folders" : "Expand all folders"}
							title={anyExpanded ? "Collapse all folders" : "Expand all folders"}
							onClick={() => saveExpanded(anyExpanded ? new Set() : new Set(allDirs))}
							className="lh-press px-1.5 text-ui text-ink-2 hover:text-ink"
						>
							{anyExpanded ? "Fold" : "Open"}
						</button>
					)}
				</div>
			)}

			<ErrorLine error={error} data-testid="tree-error" className="text-ui text-ans-wrong" />

			{loading && !tree && <LoadingLine className="px-2 text-ui" />}

			{tree && (
				<div className="min-h-0 flex-1 overflow-y-auto pr-0.5">
					{tree.linkedRoot && (
						<ul role="tree" aria-label={rootName ?? "Linked folder"} className="flex flex-col gap-0.5">
							{creatingIn === "" && <NewFolderRow parentRel="" depth={0} onCommit={onCommitNewFolder} onCancel={() => setCreatingIn(null)} />}
							{linkedRows.map((row) => (
								<div key={row.key}>
									<TreeRow
										row={row}
										selected={row.key === selectedKey}
										activeBranch={activeBranch}
										renaming={renaming === row.node.relPath}
										disabled={busy}
										actions={actions}
									/>
									{row.node.kind === "dir" && creatingIn === row.node.relPath && (
										<NewFolderRow parentRel={row.node.relPath} depth={row.depth + 1} onCommit={onCommitNewFolder} onCancel={() => setCreatingIn(null)} />
									)}
								</div>
							))}
							{linkedRows.length === 0 && creatingIn === null && (
								<li className={cn("px-2 py-3 text-ui", tree.readError ? "text-ans-wrong" : "text-ink-2")}>
									{tree.readError ? tree.readError : query.trim() ? `No matches for “${query.trim()}”.` : "This folder is empty."}
								</li>
							)}
						</ul>
					)}

					{copiedRows.length > 0 && (
						<div className={cn("flex flex-col gap-1", tree.linkedRoot && "mt-4 pt-3")}>
							<h3 className="lh-inner-title px-1.5 text-ink-2">Added to space</h3>
							<ul role="tree" aria-label="Added to space" className="flex flex-col gap-0.5">
								{copiedRows.map((row) => (
									<TreeRow
										key={row.key}
										row={row}
										selected={row.key === selectedKey}
										activeBranch={activeBranch}
										renaming={false}
										disabled={busy}
										actions={actions}
									/>
								))}
							</ul>
						</div>
					)}

					{!tree.linkedRoot && copiedRows.length === 0 && (
						<p className="px-2 py-3 text-ui text-ink-2">Link a folder or add files to browse them here.</p>
					)}

					{tree.truncated && (
						<p className="px-2 pt-2 text-ui text-ink-2">Showing the first {tree.maxEntries.toLocaleString()} items in this folder.</p>
					)}
				</div>
			)}

			{copiedToast && (
				<div data-testid="tree-copied-toast" role="status" aria-live="polite" className="lh-rise flex items-center gap-2 self-start lh-well lh-notch px-2.5 py-1 text-ui text-ink">
					<PixelIcon name="check" size={10} className="text-ans-right" />
					<span>{copiedToast}</span>
				</div>
			)}

			<ConfirmDialog copy={trashConfirm} onConfirm={confirmTrash} onClose={() => setTrashTarget(null)} />
		</div>
	);
}
