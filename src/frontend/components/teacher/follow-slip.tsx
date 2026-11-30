/**
 * FOLLOW'S SLIP at the page's foot while the teacher works (Follow on or off): one line in the
 * teacher's dark, along the foot from the window's left edge to the strip, so the two read as
 * one frame. Shows the pencil, what the teacher does now in the server's words ("Reading
 * HW7_F26.pdf, page 1", "Writing reply"), or why Follow waits with a "Go to" key, the count of
 * steps, and inline controls: Back (when Follow moved you), Following/Follow, and Stop (while
 * live) / Read (once done). A click on the line opens the round's earlier rows upward: a change
 * goes to its page, a file read opens that passage in the source pop-up. "Done, 6 steps", then
 * it leaves after DONE_MS. It rises from past the window's foot and leaves the same way, and the
 * page makes room for it as for the docked panel (--lh-follow-push).
 */
import { useCallback, useEffect, useLayoutEffect, useRef, useState, type CSSProperties } from "react";
import { Link } from "react-router";
import { ErrorLine } from "@/frontend/components/error-line";
import { useReplayOnChange } from "@/frontend/components/motion";
import { usePresence } from "@/frontend/components/presence";
import { travelMs } from "@/frontend/components/slip-travel-model";
import { barWord } from "@/frontend/components/top-bar/bar-look";
import { goLabel } from "@/frontend/components/top-bar/top-bar-model";
import { PixelIcon } from "@/frontend/components/ui/pixel-icon";
import { useFold } from "@/frontend/components/use-fold";
import { useMenuDismiss } from "@/frontend/components/use-menu-dismiss";
import { useSlipTravel } from "@/frontend/components/use-slip-travel";
import { cn } from "@/frontend/lib/utils";
import { askHref } from "./ask-place";
import { followTitle, pageName } from "./follow";
import { useStopTurn } from "./use-stop-turn";
import { useTeacher, type TeacherApi } from "./teacher-context";
import type { StepLink } from "@/shared/core";
import { RoundRows, ROUND_TYPE, useStepCite } from "./round-rows";
import type { FollowSlip as Slip } from "./use-follow-slip";
import type { TimelineRow } from "./timeline-model";

/** The line's height. The page makes room for the line, and for wrapped controls on narrow windows. */
const LINE_H = 44;
/** The page's room for the slip (main's foot padding reads it). */
const PUSH_VAR = "--lh-follow-push";
/** It is held on screen this long while it leaves. */
const LEAVE_MS = travelMs(LINE_H, "out");
const LIST_ID = "lh-follow-slip-list";
/** The words and the count step in again when they change, the words a beat after the old ones go. */
const STEP_IN = { "--lh-block-delay": "60ms" } as CSSProperties;

const ROW = "flex min-h-9 w-full items-center gap-2.5 px-4 py-1.5 text-left";

export function FollowSlip() {
	const teacher = useTeacher();
	const slip = teacher?.slip ?? null;
	const presence = usePresence(slip !== null, LEAVE_MS);
	const last = useRef(slip);
	if (slip) last.current = slip;
	const shown = slip ?? (presence.mounted ? last.current : null);
	const leaving = !slip && !!shown;
	const travel = useSlipTravel(!shown?.still, leaving, (el) => ({ by: "100%", points: el.offsetHeight }));
	const [lineH, setLineH] = useState(LINE_H);
	usePush(!!slip, !!slip?.still, lineH);
	const cite = useStepCite();
	return (
		<>
			{shown && teacher && (
				<div ref={travel.ref} data-testid="follow-slip" data-state={presence.state} data-mark={shown.view.mark} inert={leaving} className="lh-popup lh-follow-slip">
					<SlipBody slip={shown} teacher={teacher} onLink={cite.open} onHeight={setLineH} />
				</div>
			)}
			{cite.dialog}
		</>
	);
}

/** The page makes room for the slip while it is up, and gets it back the moment it starts to leave. Up with the
 *  window's first read of the round, the room is simply there: the page does not glide. */
function usePush(up: boolean, still: boolean, height: number) {
	useLayoutEffect(() => {
		const root = document.documentElement.style;
		const main = document.getElementById("lh-page");
		if (!(up && still) || !main) {
			root.setProperty(PUSH_VAR, up ? `${height}px` : "0px");
			return;
		}
		main.style.transition = "none";
		root.setProperty(PUSH_VAR, `${height}px`);
		void main.offsetHeight;
		main.style.transition = "";
	}, [up, still, height]);
	useEffect(
		() => () => {
			document.documentElement.style.removeProperty(PUSH_VAR);
		},
		[],
	);
}

function SlipBody({
	slip,
	teacher,
	onLink,
	onHeight,
}: {
	slip: Slip;
	teacher: TeacherApi;
	onLink: (link: StepLink) => void;
	/** The line's height, with any wrapped controls on narrow windows. */
	onHeight: (height: number) => void;
}) {
	const { view, chatId, open, setOpen } = slip;
	const lists = view.past.length > 0;
	const fold = useFold(open && lists);
	const button = useRef<HTMLButtonElement>(null);
	const close = useCallback(() => setOpen(false), [setOpen]);
	useMenuDismiss(open, close, button);
	const words = useRef<HTMLSpanElement>(null);
	const count = useRef<HTMLSpanElement>(null);
	useReplayOnChange(words, view.line, "lh-block-in");
	useReplayOnChange(count, view.count, "lh-block-in");
	const waiting = view.waiting;
	const key = waiting && goLabel({ following: teacher.follow, offer: waiting, held: view.paused || teacher.held });
	const { busy: stopping, error: stopError, stop } = useStopTurn(chatId, view.mark !== "done");
	const line = useRef<HTMLDivElement>(null);
	useLayoutEffect(() => {
		const el = line.current;
		if (!el) return;
		const observer = new ResizeObserver(() => onHeight(el.offsetHeight));
		observer.observe(el);
		return () => observer.disconnect();
	}, [onHeight]);
	const wordStyle = { height: LINE_H };
	return (
		<>
			{fold.mounted && (
				<div data-state={fold.state} data-lh-menu="" className="lh-collapse">
					<div>
						<RoundList rows={view.past} open={fold.state === "open"} onPick={close} onLink={onLink} />
					</div>
				</div>
			)}
			<div ref={line} className="flex flex-col">
				<div className="flex flex-wrap items-center justify-end pr-1">
					<button
						ref={button}
						type="button"
						data-testid="follow-slip-line"
						aria-expanded={lists ? open : undefined}
						aria-controls={open && lists ? LIST_ID : undefined}
						disabled={!lists}
						onClick={() => setOpen(!open)}
						style={wordStyle}
						className={cn("lh-press flex min-w-44 flex-1 items-center gap-2.5 px-4 text-left disabled:cursor-default", ROUND_TYPE, lists && "hover:bg-bar-ink/10")}
					>
						<Mark mark={view.mark} />
						<span ref={words} title={view.line} style={STEP_IN} className="min-w-0 flex-1 truncate">
							{view.line}
						</span>
						{view.count && (
							<span ref={count} data-testid="follow-slip-count" style={STEP_IN} className="font-count shrink-0">
								{view.count}
							</span>
						)}
						{lists && <PixelIcon name="chevron" className={cn("transition-transform duration-(--lh-dur) ease-(--lh-ease-out)", open ? "rotate-90" : "-rotate-90")} />}
					</button>
					<div className="flex shrink-0 items-center">
						{key && waiting && (
							<button type="button" data-testid="follow-slip-go" onClick={() => teacher.go(waiting)} className="lh-btn lh-btn-small my-[7px] mr-2 shrink-0">
								{key}
							</button>
						)}
						{teacher.returnTo && (
							<button
								type="button"
								data-testid="follow-slip-back"
								title={`Back to ${pageName(teacher.returnTo.path)}`}
								onClick={teacher.goBack}
								style={wordStyle}
								className={barWord(false)}
							>
								Back
							</button>
						)}
						<button
							type="button"
							data-testid="follow-slip-toggle"
							aria-pressed={teacher.follow}
							title={followTitle(teacher.follow, teacher.name)}
							onClick={() => teacher.setFollow(!teacher.follow)}
							style={wordStyle}
							className={barWord(teacher.follow)}
						>
							{teacher.follow ? "Following" : "Follow"}
						</button>
						{chatId &&
							(view.mark === "done" ? (
								<Link to={askHref(chatId)} data-testid="follow-slip-read" onClick={close} style={wordStyle} className={barWord(false)}>
									Read
								</Link>
							) : (
								<button type="button" data-testid="follow-slip-stop" disabled={stopping} onClick={stop} style={wordStyle} className={barWord(false)}>
									Stop
								</button>
							))}
					</div>
				</div>
				<ErrorLine error={stopError && "Stop didn't go through. Try again."} className="px-4 pb-2 text-ui text-ans-wrong" />
			</div>
		</>
	);
}

/** Before the words: the pencil, which writes while the teacher works and rests while Follow waits, or a check once it is done. */
function Mark({ mark }: { mark: Slip["view"]["mark"] }) {
	return mark === "done" ? <PixelIcon name="check" size={10} /> : <PixelIcon name="pencil-small" className={cn(mark === "live" && "ob-pulse")} />;
}

/** The round's earlier rows, newest at the bottom by the line, eight in view and the rest scrolled up. */
function RoundList({ rows, open, onPick, onLink }: { rows: readonly TimelineRow[]; open: boolean; onPick: () => void; onLink: (link: StepLink) => void }) {
	const list = useRef<HTMLOListElement>(null);
	const pinnedBottom = useRef(true);
	// Opened at its newest rows, and keeps following new rows unless the learner scrolled up.
	useLayoutEffect(() => {
		const el = list.current;
		if (!open || !el) return;
		if (pinnedBottom.current) el.scrollTop = el.scrollHeight;
	}, [open, rows.length]);
	useEffect(() => {
		if (!open) pinnedBottom.current = true;
	}, [open]);
	const onScroll = () => {
		const el = list.current;
		if (!el) return;
		pinnedBottom.current = el.scrollHeight - el.scrollTop - el.clientHeight < 24;
	};
	return (
		// A row's key shuts the list as it acts.
		<ol
			ref={list}
			id={LIST_ID}
			data-testid="follow-slip-list"
			onScroll={onScroll}
			onClick={(e) => (e.target as Element).closest("button") && onPick()}
			className="max-h-[288px] overflow-y-auto pt-2"
		>
			<RoundRows rows={rows} writing={false} testid="follow-slip-row" rowClass={ROW} onLink={onLink} />
		</ol>
	);
}
