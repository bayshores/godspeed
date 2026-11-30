/**
 * Workspace proposals (GET /api/proposals): locally detected tasks that wait for the learner's
 * approval before spending AI tokens (new study files waiting for graph extraction, and pending
 * space checks). Pure types + validator.
 */
import { isRecord, isText, oneOf } from "../is-record.ts";

/** Weight tiers in order (mirrored in crates/core/src/spaces/work_weight.rs). */
const WEIGHT_TIERS = ["light", "medium", "heavy"] as const;
export type WeightTier = (typeof WEIGHT_TIERS)[number];

/** Server-formatted weight indicator for a proposal or plan. */
export interface WorkWeight {
	tier: WeightTier;
	label: string;
}

/** One waiting study file inside a space's file proposal. */
export interface WaitingFileItem {
	id: string;
	name: string;
	estimatedTokens: number;
	sizeLabel: string;
}

/** Grouped study files indexed locally for free, waiting for the learner to extract or keep searchable. */
export interface FilesProposal {
	id: string;
	kind: "files";
	spaceId: string;
	title: string;
	weight: WorkWeight;
	files: WaitingFileItem[];
}

/** A pending space check detected locally for free (unlinked deadlines, new info files, etc.). */
export interface SpaceCheckProposal {
	id: string;
	kind: "space-check";
	spaceId: string;
	title: string;
	reasons: string[];
	weight: WorkWeight;
	askPrompt: string;
}

export type WorkspaceProposal = FilesProposal | SpaceCheckProposal;

export function readWeight(raw: unknown): WorkWeight | null {
	if (!isRecord(raw)) return null;
	const tier = oneOf(WEIGHT_TIERS, raw.tier);
	if (!tier || !isText(raw.label)) return null;
	return { tier, label: raw.label };
}

function readWaitingFile(raw: unknown): WaitingFileItem | null {
	if (!isRecord(raw) || !isText(raw.id) || !isText(raw.name) || typeof raw.estimatedTokens !== "number" || !isText(raw.sizeLabel)) return null;
	return { id: raw.id, name: raw.name, estimatedTokens: Math.max(0, Math.round(raw.estimatedTokens)), sizeLabel: raw.sizeLabel };
}

/** Parses GET /api/proposals safely; invalid entries are dropped. */
export function readProposals(raw: unknown): WorkspaceProposal[] {
	const list = isRecord(raw) && Array.isArray(raw.proposals) ? raw.proposals : Array.isArray(raw) ? raw : [];
	const out: WorkspaceProposal[] = [];
	for (const item of list) {
		if (!isRecord(item) || !isText(item.id) || !isText(item.spaceId) || !isText(item.title)) continue;
		const weight = readWeight(item.weight);
		if (!weight) continue;
		if (item.kind === "files" && Array.isArray(item.files)) {
			const files = item.files.flatMap((f) => readWaitingFile(f) ?? []);
			if (files.length > 0) out.push({ id: item.id, kind: "files", spaceId: item.spaceId, title: item.title, weight, files });
		} else if (item.kind === "space-check" && Array.isArray(item.reasons) && item.reasons.every(isText) && isText(item.askPrompt)) {
			if (item.reasons.length > 0) out.push({ id: item.id, kind: "space-check", spaceId: item.spaceId, title: item.title, reasons: item.reasons, weight, askPrompt: item.askPrompt });
		}
	}
	return out;
}
