import { useMemo, useState } from "react";
import { findDirNode, findFileNode, treeNodeKey, type FileCoverage, type FileWork, type SpaceFile, type TreeNode } from "@/shared/core";
import { LoadFailed } from "@/frontend/components/load-failed";
import { LoadingLine } from "@/frontend/components/loading";
import { Pane } from "@/frontend/components/ui/pane";
import type { PaneBounds } from "@/frontend/components/ui/pane-width-model";
import { ResizeHandle, usePaneWidth } from "@/frontend/components/ui/resize-handle";
import { FileInspector } from "./file-inspector";
import type { FileRowActions, RowPick } from "./file-row";
import { FileTree } from "./file-tree";
import { useSpaceTree } from "./file-tree-context";

const SPLIT_WIDTH: PaneBounds = { initial: 320, min: 240, max: 520 };

/**
 * Resizable split view for the Files tab's Folders mode: interactive live
 * Folder Tree on the left, Inspector & Inline Preview on the right (stacking
 * cleanly below 900px so it stays comfortable down to 640px and 480px).
 */
export function FilesSplitView({
	spaceId,
	files,
	query,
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
	files: readonly SpaceFile[];
	query: string;
	coverage: ReadonlyMap<string, FileCoverage>;
	work: ReadonlyMap<string, FileWork>;
	pickOf: (fileId: string) => RowPick;
	onPick: (fileId: string, held: boolean) => void;
	boxes: boolean;
	disabled: boolean;
	teacher: string;
	rowActions: FileRowActions;
}) {
	const { tree, loading, failed, reload } = useSpaceTree(spaceId);
	const [splitWidth, setSplitWidth] = usePaneWidth("files-split", SPLIT_WIDTH);
	const [selectedTarget, setSelectedTarget] = useState<{ kind: "dir" | "file"; relPath: string; copiedId?: string } | null>(null);

	const spaceFilesById = useMemo(() => new Map(files.map((f) => [f.id, f])), [files]);

	const selectedNode = useMemo<TreeNode | null>(() => {
		if (!tree || !selectedTarget) return null;
		if (selectedTarget.copiedId) {
			return tree.copiedFiles.find((f) => f.fileId === selectedTarget.copiedId) ?? null;
		}
		return selectedTarget.kind === "dir"
			? findDirNode(tree.tree, selectedTarget.relPath)
			: findFileNode(tree.tree, selectedTarget.relPath);
	}, [tree, selectedTarget]);

	const selectedKey = selectedNode ? treeNodeKey(selectedNode) : null;

	const onSelectNode = (node: TreeNode | null) => {
		if (!node) {
			setSelectedTarget(null);
			return;
		}
		if (node.kind === "file" && node.copied && node.fileId) {
			setSelectedTarget({ kind: "file", relPath: node.relPath, copiedId: node.fileId });
			return;
		}
		setSelectedTarget({ kind: node.kind, relPath: node.relPath });
	};

	const onMoveKind = (fileId: string, kind: "study" | "info") => {
		const f = spaceFilesById.get(fileId);
		if (f) rowActions.onKind(f, kind);
	};

	const onRemoveCopied = (fileId: string) => {
		const f = spaceFilesById.get(fileId);
		if (f) rowActions.onRemove(f);
	};

	if (failed && !tree) {
		return <LoadFailed message="Couldn't load this folder's tree." onRetry={() => void reload()} />;
	}
	if (loading && !tree) {
		return <LoadingLine className="text-ui" />;
	}
	if (!tree) return null;

	return (
		<div
			data-testid="files-split-view"
			style={{ "--lh-split-w": `${splitWidth}px` } as React.CSSProperties}
			className="grid items-start gap-(--lh-gap) @[900px]/page:grid-cols-[var(--lh-split-w)_minmax(0,1fr)]"
		>
			<Pane className="lh-card relative flex max-h-[75vh] min-h-[280px] flex-col overflow-hidden">
				<FileTree
					spaceId={spaceId}
					tree={tree}
					loading={loading}
					selectedKey={selectedKey}
					onSelectNode={onSelectNode}
					filterQuery={query}
					onMoveKind={onMoveKind}
					onRemoveCopied={onRemoveCopied}
				/>
				<div className="hidden @[900px]/page:block">
					<ResizeHandle
						side="right"
						paneKey="files-split"
						width={splitWidth}
						bounds={SPLIT_WIDTH}
						onWidth={setSplitWidth}
						label="Resize folder tree"
					/>
				</div>
			</Pane>
			<FileInspector
				spaceId={spaceId}
				tree={tree}
				selected={selectedNode}
				onSelectNode={onSelectNode}
				spaceFilesById={spaceFilesById}
				coverage={coverage}
				work={work}
				pickOf={pickOf}
				onPick={onPick}
				boxes={boxes}
				disabled={disabled}
				teacher={teacher}
				rowActions={rowActions}
			/>
		</div>
	);
}
