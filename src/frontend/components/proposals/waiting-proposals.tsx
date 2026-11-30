import { useMemo, useState } from "react";
import type { FilesProposal, SpaceCheckProposal } from "@/shared/core";
import { ErrorLine } from "@/frontend/components/error-line";
import { DUR_MS, useLeavingList } from "@/frontend/components/presence";
import { useTeacher } from "@/frontend/components/teacher/teacher-context";
import { CheckBox } from "@/frontend/components/ui/check-row";
import { chip } from "@/frontend/components/ui/chip";
import { useGuardedAction } from "@/frontend/components/use-guarded-action";
import { cn } from "@/frontend/lib/utils";
import { useProposals } from "./proposals-context";
import { summarizeSelectedFiles, toggleInSet, weightTitle, weightTone } from "./proposals-model";

/**
 * "Waiting for you" — the top section of the Teacher's Panel (Activity), showing every locally
 * detected workspace update that waits for the learner's approval before spending AI tokens.
 * Hidden when nothing waits.
 */
export function WaitingProposals() {
	const { proposals } = useProposals();
	const items = useMemo(() => proposals.map((proposal) => ({ key: proposal.id, proposal })), [proposals]);
	const shown = useLeavingList(items, DUR_MS);
	if (shown.length === 0) return null;
	return (
		<section data-testid="waiting-proposals" className="flex flex-col gap-3">
			<h3 className="lh-inner-title">Waiting for you</h3>
			<div className="flex flex-col gap-3">
				{shown.map(({ item, leaving }) => (
					<div key={item.key} data-state={leaving ? "closed" : "open"} inert={leaving} className={cn(leaving && "lh-fade")}>
						{item.proposal.kind === "files" ? <WaitingFilesBody proposal={item.proposal} /> : <SpaceCheckProposalCard proposal={item.proposal} />}
					</div>
				))}
			</div>
		</section>
	);
}

/**
 * Inline card for the Files page when the active space has newly added study files indexed locally
 * for free and waiting for the learner's choice ("Read into graph" vs "Keep searchable only").
 */
export function WaitingFilesCard({ spaceId }: { spaceId: string | null }) {
	const { filesProposalFor } = useProposals();
	const proposal = filesProposalFor(spaceId);
	if (!proposal) return null;
	return <WaitingFilesBody proposal={proposal} testId="files-waiting-card" />;
}

function WaitingFilesBody({ proposal, testId = "proposal-files-card" }: { proposal: FilesProposal; testId?: string }) {
	const { decideFiles } = useProposals();
	const action = useGuardedAction();
	// Track unchecked ids so newly arrived files start checked while preserving the learner's unchecks.
	const [unchecked, setUnchecked] = useState<ReadonlySet<string>>(() => new Set());

	const toggle = (id: string) => setUnchecked((prev) => toggleInSet(prev, id));

	const summary = summarizeSelectedFiles(proposal.files, unchecked);

	const applySelection = () => {
		const extractIds = proposal.files.filter((f) => !unchecked.has(f.id)).map((f) => f.id);
		const keepIds = proposal.files.filter((f) => unchecked.has(f.id)).map((f) => f.id);
		void action.run(() => decideFiles(proposal.spaceId, extractIds, keepIds));
	};

	const keepAllSearchable = () => {
		const allIds = proposal.files.map((f) => f.id);
		void action.run(() => decideFiles(proposal.spaceId, [], allIds));
	};

	return (
		<div data-testid={testId} className="lh-sheet flex flex-col gap-3 px-4 py-3.5">
			<div className="flex flex-col gap-1">
				<div className="flex flex-wrap items-center gap-2">
					<p className="text-item text-ink">{proposal.title}</p>
					<span data-testid="proposal-weight" className={chip(weightTone(proposal.weight.tier), "tag")}>
						{weightTitle(proposal.weight.tier)}
					</span>
					{proposal.weight.label && <span className="font-count text-ink-2">{proposal.weight.label}</span>}
				</div>
				<p className="text-ui text-ink-2">Already searchable (0 tokens).</p>
			</div>

			<ul className="flex max-h-48 flex-col gap-1 overflow-y-auto">
				{proposal.files.map((file) => {
					const checked = !unchecked.has(file.id);
					return (
						<li key={file.id}>
							<button
								type="button"
								data-testid={`proposal-file-${file.id}`}
								aria-pressed={checked}
								disabled={action.busy}
								onClick={() => toggle(file.id)}
								className="lh-press lh-notch flex w-full items-center gap-2.5 px-2 py-1.5 text-left hover:bg-(--lh-well)"
							>
								<CheckBox mark={checked ? "tick" : null} />
								<span className={cn("min-w-0 flex-1 truncate text-ui", checked ? "text-ink" : "text-ink-2")} title={file.name}>
									{file.name}
								</span>
								<span className="shrink-0 font-count text-ink-2">{file.sizeLabel}</span>
							</button>
						</li>
					);
				})}
			</ul>

			<div className="flex flex-wrap items-center justify-end gap-2.5 pt-0.5">
				<ErrorLine error={action.error} className="min-w-0 flex-1 text-ui text-ans-wrong" />
				{!summary.noneSelected && (
					<button type="button" data-testid="proposal-keep-searchable" disabled={action.busy} onClick={keepAllSearchable} className="lh-btn lh-btn-small lh-btn-quiet">
						Keep searchable (0 tokens)
					</button>
				)}
				<button type="button" data-testid="proposal-files-apply" disabled={action.busy} onClick={applySelection} className="lh-btn lh-btn-main lh-btn-small">
					{summary.primaryLabel}
				</button>
			</div>
		</div>
	);
}

function SpaceCheckProposalCard({ proposal }: { proposal: SpaceCheckProposal }) {
	const { runCheck, skipCheck } = useProposals();
	const teacher = useTeacher();
	const action = useGuardedAction();

	const askInChat = () => {
		if (!teacher?.canAsk) return;
		teacher.ask(proposal.askPrompt);
	};

	return (
		<div data-testid="proposal-check-card" className="lh-sheet flex flex-col gap-3 px-4 py-3.5">
			<div className="flex flex-wrap items-center gap-2">
				<p className="text-item text-ink">{proposal.title}</p>
				<span data-testid="proposal-weight" className={chip(weightTone(proposal.weight.tier), "tag")}>
					{weightTitle(proposal.weight.tier)}
				</span>
				{proposal.weight.label && <span className="font-count text-ink-2">{proposal.weight.label}</span>}
			</div>

			<ul className="flex flex-col gap-1 text-ui text-ink">
				{proposal.reasons.map((reason) => (
					<li key={reason} className="flex gap-2">
						<span aria-hidden className="text-ink-2">
							·
						</span>
						<span className="min-w-0 flex-1">{reason}</span>
					</li>
				))}
			</ul>

			<div className="flex flex-wrap items-center justify-end gap-2.5 pt-0.5">
				<ErrorLine error={action.error} className="min-w-0 flex-1 text-ui text-ans-wrong" />
				<button type="button" data-testid="proposal-check-skip" disabled={action.busy} onClick={() => void action.run(() => skipCheck(proposal.spaceId))} className="lh-btn lh-btn-small lh-btn-quiet">
					Skip
				</button>
				{teacher?.canAsk && (
					<button type="button" data-testid="proposal-check-ask" disabled={action.busy} onClick={askInChat} className="lh-btn lh-btn-small">
						Ask in chat
					</button>
				)}
				<button type="button" data-testid="proposal-check-run" disabled={action.busy} onClick={() => void action.run(() => runCheck(proposal.spaceId))} className="lh-btn lh-btn-main lh-btn-small">
					Run check
				</button>
			</div>
		</div>
	);
}
