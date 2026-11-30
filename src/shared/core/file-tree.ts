/**
 * Pure helpers for the live File Tree viewer (Files tab split view and Quick
 * File Tree drawer): flattening, search filtering, drag-drop checks, path
 * formatting and chat mention text.
 */
import type { TreeDirNode, TreeFileNode, TreeNode } from "./contracts/space.ts";

/** One visible row in a flattened folder tree, ready to render and navigate with arrows. */
export interface FlatTreeRow {
	/** Stable key: "copied:<fileId>" for copied files, else "linked:<relPath>". */
	key: string;
	node: TreeNode;
	depth: number;
	parentPath: string;
	/** Ancestor folder paths from root down to this row's parent (for active indent guides). */
	ancestors: readonly string[];
	expanded: boolean;
}

/** Joins a relative folder path and a child name into a POSIX path. */
export function joinTreePath(parent: string, name: string): string {
	const cleanParent = parent.replace(/^\/+|\/+$/g, "");
	const cleanName = name.replace(/^\/+|\/+$/g, "");
	return cleanParent ? `${cleanParent}/${cleanName}` : cleanName;
}

/** The parent directory's relative path ("" for a top-level entry). */
export function parentOfPath(relPath: string): string {
	const clean = relPath.replace(/^\/+|\/+$/g, "");
	const idx = clean.lastIndexOf("/");
	return idx < 0 ? "" : clean.slice(0, idx);
}

/** Builds the OS-friendly full path for a linked-folder entry. */
export function fullPathFor(linkedRoot: string | null, relPath: string): string {
	if (!linkedRoot) return relPath;
	const sep = linkedRoot.includes("\\") && !linkedRoot.includes("/") ? "\\" : "/";
	const root = linkedRoot.replace(/[\\/]+$/, "");
	const clean = relPath.replace(/^\/+|\/+$/g, "");
	if (!clean) return root;
	return `${root}${sep}${sep === "\\" ? clean.replace(/\//g, "\\") : clean}`;
}

/** True when `sourceRel` can be dragged and dropped into `targetDirRel` ("" = root). */
export function canDropInto(sourceRel: string, targetDirRel: string): boolean {
	const src = sourceRel.replace(/^\/+|\/+$/g, "");
	const dest = targetDirRel.replace(/^\/+|\/+$/g, "");
	if (!src) return false;
	if (parentOfPath(src) === dest) return false;
	if (src === dest || dest.startsWith(`${src}/`)) return false;
	return true;
}

/** Formats a byte count in plain units ("842 B", "14 KB", "2.3 MB"). */
export function formatFileSize(bytes: number): string {
	if (!Number.isFinite(bytes) || bytes < 0) return "0 B";
	if (bytes < 1024) return `${Math.round(bytes)} B`;
	const kb = bytes / 1024;
	if (kb < 1024) return `${kb < 10 ? kb.toFixed(1) : Math.round(kb)} KB`;
	const mb = kb / 1024;
	return `${mb < 10 ? mb.toFixed(1) : Math.round(mb)} MB`;
}

/** Formats a clean backticked reference for "Mention in chat". */
export function mentionTextFor(relPath: string): string {
	return `\`${relPath.replace(/`/g, "")}\``;
}

/** Collects every directory's `relPath` in `nodes` (for Expand all). */
export function allDirPaths(nodes: readonly TreeNode[]): string[] {
	const out: string[] = [];
	const walk = (list: readonly TreeNode[]) => {
		for (const n of list) {
			if (n.kind === "dir") {
				out.push(n.relPath);
				walk(n.children);
			}
		}
	};
	walk(nodes);
	return out;
}

/** Filters `nodes` by a case-insensitive substring on names/paths, keeping matching folders and ancestors. */
function filterTree(nodes: readonly TreeNode[], query: string): TreeNode[] {
	const out: TreeNode[] = [];
	for (const node of nodes) {
		const selfMatch = node.name.toLowerCase().includes(query) || node.relPath.toLowerCase().includes(query);
		if (node.kind === "file") {
			if (selfMatch) out.push(node);
		} else {
			if (selfMatch) {
				out.push(node);
			} else {
				const children = filterTree(node.children, query);
				if (children.length > 0) out.push({ ...node, children });
			}
		}
	}
	return out;
}

/** Stable key for one tree node: copied files key by fileId, linked entries by relative path. */
export function treeNodeKey(node: TreeNode): string {
	return node.kind === "file" && node.copied && node.fileId ? `copied:${node.fileId}` : `linked:${node.relPath}`;
}

/** Flattens `nodes` into visible rows according to `expanded` (auto-expanding matching branches when filtering). */
export function flattenVisibleTree(nodes: readonly TreeNode[], expanded: ReadonlySet<string>, filterQuery: string): FlatTreeRow[] {
	const q = filterQuery.trim().toLowerCase();
	const source = q ? filterTree(nodes, q) : nodes;
	const rows: FlatTreeRow[] = [];
	const visit = (list: readonly TreeNode[], depth: number, parentPath: string, ancestors: readonly string[]) => {
		for (const node of list) {
			const isDir = node.kind === "dir";
			const isExpanded = isDir && (q !== "" || expanded.has(node.relPath));
			rows.push({ key: treeNodeKey(node), node, depth, parentPath, ancestors, expanded: isExpanded });
			if (isDir && isExpanded) {
				visit(node.children, depth + 1, node.relPath, [...ancestors, node.relPath]);
			}
		}
	};
	visit(source, 0, "", []);
	return rows;
}

/** Finds a directory node by `relPath` (or null if missing). */
export function findDirNode(nodes: readonly TreeNode[], relPath: string): TreeDirNode | null {
	for (const node of nodes) {
		if (node.kind === "dir") {
			if (node.relPath === relPath) return node;
			const found = findDirNode(node.children, relPath);
			if (found) return found;
		}
	}
	return null;
}

/** Finds a file node by `relPath` (or null if missing). */
export function findFileNode(nodes: readonly TreeNode[], relPath: string): TreeFileNode | null {
	for (const node of nodes) {
		if (node.kind === "file" && node.relPath === relPath) return node;
		if (node.kind === "dir") {
			const found = findFileNode(node.children, relPath);
			if (found) return found;
		}
	}
	return null;
}

/** Splits a relative path into clickable breadcrumb segments. */
export function pathBreadcrumbs(relPath: string): { label: string; relPath: string }[] {
	const parts = relPath.replace(/^\/+|\/+$/g, "").split("/").filter(Boolean);
	return parts.map((label, i) => ({ label, relPath: parts.slice(0, i + 1).join("/") }));
}
