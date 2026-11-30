import { useMemo } from "react";
import { useNavigate } from "react-router";
import {
	findDirNode,
	folderName,
	formatFileSize,
	fullPathFor,
	pathBreadcrumbs,
	type FileCoverage,
	type FileWork,
	type SpaceFile,
	type SpaceTreeResponse,
	type TreeDirNode,
	type TreeFileNode,
	type TreeNode,
} from "@/shared/core";
import { CopyButton } from "@/frontend/components/copy-button";
import { SMALL_BTN } from "@/frontend/components/ui/card-parts";
import { chip } from "@/frontend/components/ui/chip";
import { Pane } from "@/frontend/components/ui/pane";
import { PixelIcon } from "@/frontend/components/ui/pixel-icon";
import { cn } from "@/frontend/lib/utils";
import { FileRow, type FileRowActions, type RowPick } from "./file-row";
import { fileBrowserName, fileType, kindTitle } from "./files-model";
import { FilePreview } from "./file-preview";
import { mentionInChat } from "./mention-bridge";

/** Clickable breadcrumb path (`Root › Week 1 › notes.md`). */
function Breadcrumbs({
	rootLabel,
	relPath,
	onSelectRoot,
	onSelectDir,
}: {
	rootLabel: string;
	relPath: string;
	onSelectRoot: () => void;
	onSelectDir: (relPath: string) => void;
}) {
	const crumbs = useMemo(() => pathBreadcrumbs(relPath), [relPath]);
	return (
		<nav aria-label="Folder path" className="flex flex-wrap items-center gap-1 text-ui text-ink-2">
			<button type="button" onClick={onSelectRoot} className="lh-press hover:text-ink">
				{rootLabel}
			</button>
			{crumbs.map((c, i) => {
				const last = i === crumbs.length - 1;
				return (
					<span key={c.relPath} className="flex items-center gap-1">
						<span aria-hidden className="text-ink-3">
							›
						</span>
						{last ? (
							<span className="font-medium text-ink">{c.label}</span>
						) : (
							<button type="button" onClick={() => onSelectDir(c.relPath)} className="lh-press hover:text-ink">
								{c.label}
							</button>
						)}
					</span>
				);
			})}
		</nav>
	);
}

/**
 * Right-hand inspector pane of the Files tab split view:
 * - For a selected file: breadcrumbs, quick copy pills (name, relative path,
 *   full path), Mention in chat, Open, Show in Finder, Study/pick action, and
 *   the live inline preview (Markdown, text/code, or PDF pages).
 * - For a selected folder (or root): folder breadcrumb, copy path, and the
 *   direct child files & subfolders inside it (with full FileRow picking).
 */
export function FileInspector({
	spaceId,
	tree,
	selected,
	onSelectNode,
	spaceFilesById,
	coverage,
	work,
	pickOf,
	onPick,
	boxes,
	disabled,
	teacher,
	rowActions,
}: {
	spaceId: string;
	tree: SpaceTreeResponse;
	selected: TreeNode | null;
	onSelectNode: (node: TreeNode | null) => void;
	spaceFilesById: ReadonlyMap<string, SpaceFile>;
	coverage: ReadonlyMap<string, FileCoverage>;
	work: ReadonlyMap<string, FileWork>;
	pickOf: (fileId: string) => RowPick;
	onPick: (fileId: string, held: boolean) => void;
	boxes: boolean;
	disabled: boolean;
	teacher: string;
	rowActions: FileRowActions;
}) {
	const navigate = useNavigate();
	const desktop = typeof window !== "undefined" ? window.lh : undefined;
	const rootLabel = tree.linkedRoot ? folderName(tree.linkedRoot) : "Files";

	const selectDirByPath = (rel: string) => {
		const dir = findDirNode(tree.tree, rel);
		if (dir) onSelectNode(dir);
	};

	if (selected && selected.kind === "file") {
		const fileNode: TreeFileNode = selected;
		const fullPath = fileNode.fullPath ?? fullPathFor(tree.linkedRoot, fileNode.relPath);
		const tracked = fileNode.fileId ? spaceFilesById.get(fileNode.fileId) : undefined;
		const picked = tracked ? pickOf(tracked.id) : null;
		const cov = tracked ? coverage.get(tracked.id) : undefined;

		return (
			<Pane data-testid="file-inspector" className="lh-card flex min-w-0 flex-col gap-4">
				<div className="flex flex-col gap-2">
					{!fileNode.copied && (
						<Breadcrumbs
							rootLabel={rootLabel}
							relPath={fileNode.relPath}
							onSelectRoot={() => onSelectNode(null)}
							onSelectDir={selectDirByPath}
						/>
					)}
					<div className="flex flex-wrap items-center gap-3">
						<span
							aria-hidden
							className={cn(
								"flex h-9 min-w-12 shrink-0 items-center justify-center px-2 lh-notch font-count",
								fileNode.spaceKind === "study" ? "bg-ink text-(--background)" : "lh-well text-ink-2",
							)}
						>
							{fileType(fileNode.name) || "TXT"}
						</span>
						<div className="min-w-0 flex-1">
							<h2 data-testid="inspector-file-name" className="lh-card-title break-words">
								{fileNode.name}
							</h2>
							<p className="flex flex-wrap items-center gap-2 text-ui text-ink-2">
								<span>{formatFileSize(fileNode.size)}</span>
								{fileNode.supported && fileNode.spaceKind && (
									<span className={chip(fileNode.spaceKind === "study" ? "lit" : "well", "tag")}>
										{kindTitle(fileNode.spaceKind)}
									</span>
								)}
								{!fileNode.supported && <span className={chip("well", "tag")}>Not indexed</span>}
								{cov && cov.facts > 0 && (
									<span>
										{cov.inLessons} of {cov.facts} facts studied
									</span>
								)}
							</p>
						</div>
					</div>
				</div>

				{/* Copy & quick action bar */}
				<div className="flex flex-wrap items-center gap-2">
					<CopyButton text={fileNode.name} data-testid="inspector-copy-name" className={SMALL_BTN}>
						Copy name
					</CopyButton>
					{!fileNode.copied && (
						<CopyButton text={fileNode.relPath} data-testid="inspector-copy-rel" className={SMALL_BTN}>
							Copy relative path
						</CopyButton>
					)}
					<CopyButton text={fullPath} data-testid="inspector-copy-full" className={SMALL_BTN}>
						Copy full path
					</CopyButton>
					<button
						type="button"
						data-testid="inspector-mention"
						onClick={() => mentionInChat(fileNode.relPath, (to) => void navigate(to))}
						className={SMALL_BTN}
					>
						Mention in chat
					</button>
					{desktop?.openPath && (
						<button type="button" data-testid="inspector-open" onClick={() => void desktop.openPath?.(fullPath)} className={SMALL_BTN}>
							Open
						</button>
					)}
					{desktop?.showInFolder && (
						<button type="button" data-testid="inspector-show" onClick={() => void desktop.showInFolder?.(fullPath)} className={SMALL_BTN}>
							Show in {fileBrowserName(desktop.platform)}
						</button>
					)}
					{tracked && (
						<button
							type="button"
							data-testid="inspector-pick-study"
							disabled={disabled}
							onClick={() => onPick(tracked.id, picked === "held")}
							className={cn("lh-btn lh-btn-small shrink-0", picked === "picked" && "lh-btn-main")}
						>
							{picked === "picked" ? "Picked to study" : "Pick to study"}
						</button>
					)}
				</div>

				<FilePreview
					spaceId={spaceId}
					target={fileNode.copied && fileNode.fileId ? { fileId: fileNode.fileId } : { path: fileNode.relPath }}
				/>
			</Pane>
		);
	}

	// Folder (or root) view
	const dirNode: TreeDirNode | null = selected?.kind === "dir" ? selected : null;
	const entries: TreeNode[] = dirNode ? dirNode.children : [...tree.tree, ...tree.copiedFiles];
	const childDirs = entries.filter((e): e is TreeDirNode => e.kind === "dir");
	const childFiles = entries.filter((e): e is TreeFileNode => e.kind === "file");
	const trackedChildren = childFiles
		.map((f) => (f.fileId ? spaceFilesById.get(f.fileId) : undefined))
		.filter((f): f is SpaceFile => f !== undefined);
	const otherChildren = childFiles.filter((f) => !f.fileId || !spaceFilesById.has(f.fileId));
	const folderFullPath = dirNode ? fullPathFor(tree.linkedRoot, dirNode.relPath) : tree.linkedRoot;

	return (
		<Pane data-testid="file-inspector" className="lh-card flex min-w-0 flex-col gap-4">
			<div className="flex flex-wrap items-start justify-between gap-3">
				<div className="flex min-w-0 flex-col gap-1">
					{dirNode && (
						<Breadcrumbs
							rootLabel={rootLabel}
							relPath={dirNode.relPath}
							onSelectRoot={() => onSelectNode(null)}
							onSelectDir={selectDirByPath}
						/>
					)}
					<h2 className="lh-card-title">{dirNode ? dirNode.name : rootLabel}</h2>
				</div>
				{folderFullPath && (
					<div className="flex flex-wrap items-center gap-2">
						<CopyButton text={folderFullPath} data-testid="inspector-copy-folder-path" className={SMALL_BTN}>
							Copy path
						</CopyButton>
						{desktop?.openPath && (
							<button type="button" onClick={() => void desktop.openPath?.(folderFullPath)} className={SMALL_BTN}>
								Show in {fileBrowserName(desktop.platform)}
							</button>
						)}
					</div>
				)}
			</div>

			{childDirs.length > 0 && (
				<div className="flex flex-col gap-2">
					<h3 className="lh-inner-title text-ink-2">Folders</h3>
					<div className="flex flex-wrap gap-2">
						{childDirs.map((dir) => (
							<button
								key={dir.relPath}
								type="button"
								data-testid={`inspector-folder-${dir.relPath}`}
								onClick={() => onSelectNode(dir)}
								className="lh-press flex items-center gap-2 lh-well lh-notch px-3 py-1.5 text-ui text-ink hover:bg-tone"
							>
								<PixelIcon name="folder" size={11} className="text-(--lh-spot)" />
								<span>{dir.name}</span>
								<span className="font-count text-ink-2 tabular-nums">{dir.children.length}</span>
							</button>
						))}
					</div>
				</div>
			)}

			{trackedChildren.length > 0 && (
				<div className="flex flex-col gap-1">
					<h3 className="lh-inner-title text-ink-2">Space files</h3>
					<ul className="flex flex-col">
						{trackedChildren.map((file) => (
							<FileRow
								key={file.id}
								file={file}
								leaving={false}
								joined={false}
								coverage={coverage.get(file.id)}
								work={work.get(file.id)}
								pick={pickOf(file.id)}
								onPick={onPick}
								boxes={boxes}
								disabled={disabled}
								teacher={teacher}
								actions={rowActions}
							/>
						))}
					</ul>
				</div>
			)}

			{otherChildren.length > 0 && (
				<div className="flex flex-col gap-1">
					<h3 className="lh-inner-title text-ink-2">Other files in this folder</h3>
					<ul className="flex flex-col gap-0.5">
						{otherChildren.map((file) => {
							const full = file.fullPath ?? fullPathFor(tree.linkedRoot, file.relPath);
							return (
								<li key={file.relPath} className="flex items-center gap-3 lh-notch px-2 py-1.5 hover:bg-(--lh-well)">
									<button
										type="button"
										onClick={() => onSelectNode(file)}
										className="flex min-w-0 flex-1 items-center gap-3 text-left"
									>
										<span className="flex h-7 w-11 shrink-0 items-center justify-center lh-well lh-notch font-mono text-sm text-ink-2">
											{fileType(file.name) || "FILE"}
										</span>
										<span className="min-w-0 flex-1 truncate text-ui text-ink-2">{file.name}</span>
										<span className="shrink-0 text-ui text-ink-2">{formatFileSize(file.size)}</span>
									</button>
									<CopyButton text={full} className={SMALL_BTN}>
										Copy path
									</CopyButton>
								</li>
							);
						})}
					</ul>
				</div>
			)}

			{entries.length === 0 && (
				<p className="text-ui text-ink-2">This folder is empty. Drop files onto a folder in the tree or click New folder to get started.</p>
			)}
		</Pane>
	);
}
