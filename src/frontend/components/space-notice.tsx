/**
 * The corner cards from godspeed's own upkeep of a space. A change
 * card says what a background check changed ("Claude Code updated CSE 21"),
 * with Undo and a close key that removes it for good. An overdue card asks
 * "Done?" about the oldest deadline that just went by, with Done and Not yet,
 * on every page but Home, whose card asks. A gap card says a space looks to be
 * missing a deadline (gap-card.tsx). All are the "quiet" kind: folded into the
 * strip, never timed, so they wait for the learner. All wait while a lesson or
 * mock is open.
 */

import { useMemo, useState } from "react";
import { DEFAULT_TEACHER_NAME } from "@/shared/core";
import { useLocation } from "react-router";
import { useMinute } from "@/frontend/components/countdown";
import { overdueToAsk } from "@/frontend/components/home-page/home-page-model";
import type { OpenDeadline } from "@/frontend/components/deadlines-model";
import { GapCard } from "@/frontend/components/gap-card";
import { gapToShow } from "@/frontend/components/gap-card-model";
import { rowMotion } from "@/frontend/components/motion";
import { NoticeCard, NoticeText } from "@/frontend/components/notice-card";
import { useListMotion } from "@/frontend/components/presence";
import { useServerEvent } from "@/frontend/components/server-events";
import { useSpaces } from "@/frontend/components/space-context";
import { useOpenInSpace } from "@/frontend/components/use-join-space";
import { useTeacher } from "@/frontend/components/teacher/teacher-context";
import { followHeld } from "@/frontend/components/teacher/follow";
import { InNoticeStack } from "@/frontend/components/strip/peek-sheet";
import { CheckRow } from "@/frontend/components/ui/check-row";
import { useHeld } from "@/frontend/components/use-held";
import { useOpenDeadlines } from "@/frontend/components/use-open-deadlines";
import { useSheetGlide } from "@/frontend/components/use-sheet-glide";
import { send } from "@/frontend/lib/api";
import { addCheck, cardLines, changeHref, undoneWords, type SpaceCheck } from "./space-notice-model";
import { ErrorLine } from "@/frontend/components/error-line";

const AFTER_UNDO_MS = 3_000;

export function SpaceNotice() {
	const { pathname } = useLocation();
	const now = useMinute();
	const { deadlines, overdueAsked, gaps } = useOpenDeadlines();
	const { spaces, active } = useSpaces();
	const [checks, setChecks] = useState<SpaceCheck[]>([]);
	// Gaps the learner handed the teacher: no card for them until the window starts again.
	const [updated, setUpdated] = useState<ReadonlySet<string>>(new Set());
	useServerEvent("space-checked", (check) => setChecks((prev) => addCheck(prev, check)));
	if (typeof document === "undefined" || followHeld(pathname, true)) return null;
	// On Home the late card is the one place that asks.
	const overdue = pathname !== "/" && deadlines && now !== null ? overdueToAsk(deadlines, overdueAsked, now) : [];
	const gap = gapToShow(gaps, { pathname, active }, new Set(spaces.map((s) => s.id)), updated);
	return (
		<InNoticeStack>
			{checks.map((check) => (
				<ChangeCard key={check.spaceId} check={check} onDone={() => setChecks((prev) => prev.filter((c) => c !== check))} />
			))}
			{overdue.length > 0 && now !== null && <OverdueCard key="overdue" deadlines={overdue} />}
			{gap && <GapCard key={gap.key} gap={gap} onUpdate={() => setUpdated((prev) => new Set(prev).add(gap.key))} />}
		</InNoticeStack>
	);
}

type Mode = { kind: "ready" } | { kind: "busy" } | { kind: "undone"; title: string; left: string | null } | { kind: "error"; message: string };

function ChangeCard({ check, onDone }: { check: SpaceCheck; onDone: () => void }) {
	const { spaces } = useSpaces();
	const teacher = useTeacher()?.name ?? DEFAULT_TEACHER_NAME;
	const openInSpace = useOpenInSpace();
	const [mode, setMode] = useState<Mode>({ kind: "ready" });
	// It waits for the learner until undone, then goes.
	const handlers = useHeld(mode.kind === "undone" ? AFTER_UNDO_MS : null, onDone);

	const closeKey = { onClick: onDone, testId: "space-notice-close" };
	const name = spaces.find((s) => s.id === check.spaceId)?.name ?? "a space";
	const { shown, more } = cardLines(check.lines);
	const undo = async () => {
		setMode({ kind: "busy" });
		const { error, body } = await send(`/api/spaces/${encodeURIComponent(check.spaceId)}/checks/${encodeURIComponent(check.run)}/undo`, { method: "POST" });
		setMode(error ? { kind: "error", message: error } : { kind: "undone", ...undoneWords(body) });
	};
	const open = () => {
		if (mode.kind === "undone") return;
		openInSpace(check.spaceId, changeHref(check.lines));
	};

	if (mode.kind === "undone") {
		return (
			<NoticeCard data-testid="space-notice" kind="quiet" {...handlers} title={mode.title} close={closeKey}>
				{mode.left && <NoticeText>{mode.left}</NoticeText>}
			</NoticeCard>
		);
	}
	return (
		<NoticeCard
			data-testid="space-notice"
			kind="quiet"
			{...handlers}
			title={`${teacher} updated ${name}`}
			close={closeKey}
			onClick={open}
			actions={
				<button
					type="button"
					data-testid="space-notice-undo"
					disabled={mode.kind === "busy"}
					onClick={(e) => {
						e.stopPropagation();
						void undo();
					}}
					className="lh-btn"
				>
					Undo
				</button>
			}
		>
			<button type="button" data-testid="space-notice-open" className="flex cursor-pointer flex-col gap-1 text-left">
				{shown.map((line) => (
					<NoticeText key={line}>{line}</NoticeText>
				))}
				{more > 0 && <NoticeText>{`and ${more} more`}</NoticeText>}
				{/* The agent's own line mostly retells the change lines: two lines at most. */}
				{check.said && (
					<NoticeText title={check.said}>
						<span className="line-clamp-2">{check.said}</span>
					</NoticeText>
				)}
			</button>
			<ErrorLine error={mode.kind === "error" ? mode.message : null} className="text-(length:--text-sm) text-ans-wrong" />
		</NoticeCard>
	);
}

function OverdueCard({ deadlines }: { deadlines: readonly OpenDeadline[] }) {
	const { markDone, reload } = useOpenDeadlines();
	const [busy, setBusy] = useState(false);
	const [error, setError] = useState<string | null>(null);
	const [ticked, setTicked] = useState<ReadonlySet<string>>(() => new Set());
	const multi = deadlines.length > 1;
	const glide = useSheetGlide(false, true);
	const items = useMemo(() => deadlines.map((d) => ({ key: d.id, deadline: d })), [deadlines]);
	const rows = useListMotion(items);

	const toggle = (id: string) => {
		setTicked((prev) => {
			const next = new Set(prev);
			if (next.has(id)) next.delete(id);
			else next.add(id);
			return next;
		});
	};

	const activeTicked = deadlines.filter((d) => ticked.has(d.id));

	const saveDone = async () => {
		const targets = multi ? activeTicked : deadlines.slice(0, 1);
		if (targets.length === 0) return;
		setBusy(true);
		setError(null);
		for (const d of targets) {
			const saved = await markDone(d);
			if (!saved) break;
			setTicked((prev) => {
				if (!prev.has(d.id)) return prev;
				const next = new Set(prev);
				next.delete(d.id);
				return next;
			});
		}
		setBusy(false);
	};

	const notYet = async () => {
		const targets = multi ? deadlines.filter((d) => !ticked.has(d.id)) : deadlines.slice(0, 1);
		if (targets.length === 0) return;
		setBusy(true);
		setError(null);
		let failed: string | null = null;
		let anySaved = false;
		for (const d of targets) {
			const result = await send(`/api/deadlines/${encodeURIComponent(d.spaceId)}/${encodeURIComponent(d.id)}/not-yet`, { method: "POST" });
			if (result.error) {
				failed = result.error;
				break;
			}
			anySaved = true;
		}
		if (anySaved) await reload();
		setBusy(false);
		if (failed) setError(failed);
	};

	const single = deadlines[0]!;
	return (
		<div ref={glide}>
			<NoticeCard
				data-testid="overdue-notice"
				kind="quiet"
				title={multi ? "Which of these are done?" : `Is ${single.name} done?`}
				actions={
					<>
						<button type="button" data-testid="overdue-notice-done" disabled={busy || (multi && activeTicked.length === 0)} onClick={() => void saveDone()} className="lh-btn">
							Mark done
						</button>
						<button type="button" data-testid="overdue-notice-not-yet" disabled={busy || (multi && activeTicked.length === deadlines.length)} onClick={() => void notYet()} className="lh-btn">
							Not yet
						</button>
					</>
				}
			>
				{multi && (
					<ul data-testid="overdue-notice-list" className="flex flex-col">
						{rows.map(({ item: { deadline: d }, leaving, joined }) => (
							<li key={d.id} {...rowMotion(leaving, joined)}>
								<CheckRow testid={`overdue-notice-check-${d.id}`} label={d.name} note={d.spaceName} checked={ticked.has(d.id)} disabled={busy} wrap onToggle={() => toggle(d.id)} />
							</li>
						))}
					</ul>
				)}
				<ErrorLine error={error} className="text-(length:--text-sm) text-ans-wrong" />
			</NoticeCard>
		</div>
	);
}
