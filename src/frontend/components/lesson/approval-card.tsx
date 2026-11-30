import { createContext, useContext, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { isImeComposing, type PermissionApproval, type PlanApproval, type WorkApproval } from "@/shared/core";
import { ErrorLine } from "@/frontend/components/error-line";
import { DUR_MS, useLeavingList } from "@/frontend/components/presence";
import { CheckBox } from "@/frontend/components/ui/check-row";
import { chip } from "@/frontend/components/ui/chip";
import { useFold } from "@/frontend/components/use-fold";
import { useGuardedAction } from "@/frontend/components/use-guarded-action";
import { toggleInSet, weightTitle, weightTone } from "@/frontend/components/proposals/proposals-model";
import { cn } from "@/frontend/lib/utils";
import type { Arrive } from "@/frontend/components/presence";

/** What the lesson page does when a card comes while the desk is up: glides it into view once. */
export const AskShownContext = createContext<((card: HTMLElement) => void) | null>(null);

/** The learner's response to a permission question or Plan Card. */
export interface ApprovalReply {
	allow: boolean;
	message?: string;
	selectedIds?: string[];
}

/** Sends the learner's answer to one card: the error line, or null. */
type AnswerApproval = (id: string, reply: ApprovalReply) => Promise<string | null>;

/**
 * What the teacher waits for the learner to allow, under the desk's steps or a cheat sheet's
 * request: permission cards (Deny / Instead… / Allow) and interactive Plan Cards (checkable steps,
 * weight badge, Cancel / Do it differently / Approve), oldest first. A card opens its room under
 * the rows as it fades in, and when it is answered, or denied by Stop or the turn's end, it folds
 * shut as it fades out. One there when the desk first shows is simply there.
 */
export function ApprovalCards({ approvals, slot, arrive, answer, className }: { approvals: readonly WorkApproval[]; slot: string; arrive: Arrive; answer: AnswerApproval; className?: string }) {
	const items = useMemo(() => approvals.map((approval) => ({ key: approval.id, approval })), [approvals]);
	const shown = useLeavingList(items, DUR_MS);
	if (shown.length === 0) return null;
	return (
		<div data-testid="desk-approvals" className={cn("flex flex-col", className)}>
			{shown.map(({ item, leaving }) => (
				<CardFrame key={item.key} approval={item.approval} leaving={leaving} live={!!arrive(`${slot}:ask:${item.key}`)} answer={answer} />
			))}
		</div>
	);
}

function CardFrame({ approval, leaving, live, answer }: { approval: WorkApproval; leaving: boolean; live: boolean; answer: AnswerApproval }) {
	// Decided when the card first shows: one that came while the desk was up opens its room.
	const [arrived] = useState(live);
	const [ready, setReady] = useState(!arrived);
	useEffect(() => setReady(true), []);
	const fold = useFold(ready && !leaving);
	const shown = useContext(AskShownContext);
	const box = useRef<HTMLDivElement>(null);
	const told = useRef(false);
	useLayoutEffect(() => {
		if (!arrived || told.current || !box.current) return;
		told.current = true;
		shown?.(box.current);
	});
	if (!fold.mounted) return null;
	return (
		<div className="lh-collapse" data-state={fold.state}>
			<div>
				<div
					ref={box}
					data-testid="approval-card"
					data-kind={approval.kind}
					data-state={leaving ? "closed" : "open"}
					inert={leaving}
					className={cn("lh-sheet mt-3 flex flex-col gap-3 px-3.5 py-3", (arrived || leaving) && "lh-fade")}
				>
					{approval.kind === "plan" ? (
						<PlanCardBody approval={approval} send={answer} />
					) : (
						<PermissionCardBody approval={approval} send={answer} />
					)}
				</div>
			</div>
		</div>
	);
}

/** Inline one-line steering box shared by Permission ("Instead…") and Plan ("Do it differently"). */
function InsteadBox({
	open,
	busy,
	placeholder,
	onSubmit,
	onClose,
}: {
	open: boolean;
	busy: boolean;
	placeholder: string;
	onSubmit: (note: string) => void;
	onClose: () => void;
}) {
	const [note, setNote] = useState("");
	const inputRef = useRef<HTMLInputElement>(null);
	const fold = useFold(open);
	useEffect(() => {
		if (open) inputRef.current?.focus();
	}, [open]);
	if (!fold.mounted) return null;
	const trimmed = note.trim();
	const send = () => {
		if (!trimmed || busy) return;
		onSubmit(trimmed);
	};
	return (
		<div className="lh-collapse" data-state={fold.state}>
			<div className="flex flex-wrap items-center gap-2 pt-1">
				<input
					ref={inputRef}
					type="text"
					data-testid="approval-instead-input"
					value={note}
					disabled={busy}
					onChange={(e) => setNote(e.target.value)}
					onKeyDown={(e) => {
						if (e.key === "Enter" && !isImeComposing(e)) {
							e.preventDefault();
							send();
						} else if (e.key === "Escape") {
							e.preventDefault();
							onClose();
						}
					}}
					placeholder={placeholder}
					className="lh-well lh-notch h-10 min-w-0 flex-1 basis-[200px] px-3 text-ui text-ink outline-none"
				/>
				<button type="button" data-testid="approval-instead-cancel" disabled={busy} onClick={onClose} className="lh-btn lh-btn-small lh-btn-quiet">
					Back
				</button>
				<button type="button" data-testid="approval-instead-send" disabled={busy || !trimmed} onClick={send} className="lh-btn lh-btn-main lh-btn-small">
					Send
				</button>
			</div>
		</div>
	);
}

function PermissionCardBody({ approval, send }: { approval: PermissionApproval; send: AnswerApproval }) {
	const answer = useGuardedAction();
	const [steering, setSteering] = useState(false);
	const { subject } = approval;
	const reply = (payload: ApprovalReply) => void answer.run(() => send(approval.id, payload));
	return (
		<>
			<p className="text-ui leading-5 text-ink">{approval.text}</p>
			{subject && (
				<p data-testid="approval-subject" data-kind={subject.kind} className={cn("lh-paper lh-sheet line-clamp-4 px-3 py-2 text-ui leading-5 break-words whitespace-pre-wrap", subject.kind === "command" && "font-mono")}>
					{subject.text}
				</p>
			)}
			<InsteadBox
				open={steering}
				busy={answer.busy}
				placeholder="Tell the teacher what to do instead…"
				onSubmit={(message) => reply({ allow: false, message })}
				onClose={() => setSteering(false)}
			/>
			<div className="flex flex-wrap items-center justify-end gap-3">
				<ErrorLine error={answer.error} className="min-w-0 flex-1 text-ui leading-5 text-ans-wrong" />
				{!steering && (
					<>
						<button type="button" data-testid="approval-deny" disabled={answer.busy} onClick={() => reply({ allow: false })} className="lh-btn lh-btn-small lh-btn-quiet">
							Deny
						</button>
						<button type="button" data-testid="approval-instead" disabled={answer.busy} onClick={() => setSteering(true)} className="lh-btn lh-btn-small">
							Instead…
						</button>
						<button type="button" data-testid="approval-allow" disabled={answer.busy} onClick={() => reply({ allow: true })} className="lh-btn lh-btn-main lh-btn-small">
							Allow
						</button>
					</>
				)}
			</div>
		</>
	);
}

function PlanCardBody({ approval, send }: { approval: PlanApproval; send: AnswerApproval }) {
	const answer = useGuardedAction();
	const [steering, setSteering] = useState(false);
	const [selected, setSelected] = useState<ReadonlySet<string>>(() => new Set(approval.items.map((item) => item.id)));

	const toggle = (id: string) => setSelected((prev) => toggleInSet(prev, id));

	const reply = (payload: ApprovalReply) => void answer.run(() => send(approval.id, payload));
	const total = approval.items.length;
	const chosen = approval.items.filter((item) => selected.has(item.id)).map((item) => item.id);
	const approveLabel = chosen.length === total ? "Approve" : `Approve ${chosen.length} of ${total}`;

	return (
		<div data-testid="plan-approval-card" className="flex flex-col gap-3">
			<div className="flex flex-col gap-1">
				<div className="flex flex-wrap items-center gap-2">
					<p className="text-item text-ink">{approval.title}</p>
					<span data-testid="plan-approval-weight" className={chip(weightTone(approval.weight.tier), "tag")}>
						{weightTitle(approval.weight.tier)}
					</span>
					{approval.weight.label && <span className="font-count text-ink-2">{approval.weight.label}</span>}
				</div>
				{approval.summary && <p className="text-ui text-ink-2">{approval.summary}</p>}
			</div>

			{total > 0 && (
				<ul className="flex flex-col gap-1">
					{approval.items.map((item) => {
						const checked = selected.has(item.id);
						return (
							<li key={item.id}>
								<button
									type="button"
									data-testid={`plan-item-${item.id}`}
									aria-pressed={checked}
									disabled={answer.busy}
									onClick={() => toggle(item.id)}
									className="lh-press lh-notch flex w-full items-start gap-2.5 px-2 py-1.5 text-left hover:bg-(--lh-well)"
								>
									<CheckBox mark={checked ? "tick" : null} className="mt-0.5" />
									<span className="flex min-w-0 flex-1 flex-col">
										<span className={cn("text-ui leading-5", checked ? "text-ink" : "text-ink-2")}>{item.label}</span>
										{item.detail && <span className="text-ui text-ink-2">{item.detail}</span>}
									</span>
								</button>
							</li>
						);
					})}
				</ul>
			)}

			<InsteadBox
				open={steering}
				busy={answer.busy}
				placeholder="How should the teacher do this instead?"
				onSubmit={(message) => reply({ allow: false, message })}
				onClose={() => setSteering(false)}
			/>

			<div className="flex flex-wrap items-center justify-end gap-2.5">
				<ErrorLine error={answer.error} className="min-w-0 flex-1 text-ui leading-5 text-ans-wrong" />
				{!steering && (
					<>
						<button type="button" data-testid="approval-deny" disabled={answer.busy} onClick={() => reply({ allow: false })} className="lh-btn lh-btn-small lh-btn-quiet">
							Cancel
						</button>
						<button type="button" data-testid="approval-instead" disabled={answer.busy} onClick={() => setSteering(true)} className="lh-btn lh-btn-small">
							Do it differently
						</button>
						<button
							type="button"
							data-testid="approval-allow"
							disabled={answer.busy || (total > 0 && chosen.length === 0)}
							onClick={() => reply({ allow: true, ...(total > 0 ? { selectedIds: chosen } : {}) })}
							className="lh-btn lh-btn-main lh-btn-small"
						>
							{approveLabel}
						</button>
					</>
				)}
			</div>
		</div>
	);
}
