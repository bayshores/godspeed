import { memo, useRef } from "react";
import { Link } from "react-router";
import type { LessonProgress } from "@/shared/core";
import { rowMotion, useReplayOnChange } from "@/frontend/components/motion";
import { useLastWhileClosing } from "@/frontend/components/presence";
import { MAIN_KEY } from "@/frontend/components/ui/big-key";
import { Pane } from "@/frontend/components/ui/pane";
import { useFold } from "@/frontend/components/use-fold";
import { useSheetGlide } from "@/frontend/components/use-sheet-glide";
import { cn } from "@/frontend/lib/utils";
import { keyLabel, leftWhen, stepBlocks } from "./lesson-record-model";
import { LessonList, MoreButton, RenameFailed, SpaceSquare, StepBlocks, TitleCell, blocksLabel, type LessonSpace } from "./lesson-rows";
import { lessonHref, problemsDone } from "./overview-model";
import type { LessonActions } from "./use-lesson-actions";

/**
 * CONTINUE (Progress, top of the side column; and Home): the newest unfinished
 * lesson, large, with when it was left and where, its steps, then More and the
 * continue key; the older unfinished ones follow as rows. In a card wider than
 * a side column More and the key end the lesson's block. The card opens with
 * the first unfinished lesson and folds away with the last.
 */
export const ContinueCard = memo(function ContinueCard({
	lessons,
	nowMs,
	actions,
	main = true,
	className,
	spaces,
}: {
	/** The unfinished lessons, newest first. */
	lessons: readonly LessonProgress[];
	nowMs: number;
	actions: LessonActions;
	/** Draw Continue as the page's bright main key. */
	main?: boolean;
	className?: string;
	/** Each lesson's space name and colour (Home, where lessons span spaces). */
	spaces?: ReadonlyMap<string, LessonSpace>;
}) {
	const open = lessons.length > 0;
	const fold = useFold(open);
	// The lessons it held, while it folds away.
	const { shown } = useLastWhileClosing(open ? lessons : null);
	if (!fold.mounted || !shown) return null;
	return (
		<div className={cn("lh-collapse", className)} data-state={fold.state}>
			<div>
				<ContinueSheet lessons={shown} nowMs={nowMs} actions={actions} leaving={!open} main={main} spaces={spaces} />
			</div>
		</div>
	);
});

function ContinueSheet({
	lessons,
	nowMs,
	actions,
	leaving,
	main,
	spaces,
}: {
	lessons: readonly LessonProgress[];
	nowMs: number;
	actions: LessonActions;
	leaving: boolean;
	main: boolean;
	spaces?: ReadonlyMap<string, LessonSpace>;
}) {
	const newest = lessons[0]!;
	const swap = useRef<HTMLDivElement>(null);
	// Another lesson at the top: its block redraws stepped.
	useReplayOnChange(swap, newest.chatId, "lh-set");
	const glide = useSheetGlide(false, true);
	const blocks = stepBlocks(newest);
	const space = spaces?.get(newest.chatId);
	const when = leftWhen(newest, nowMs);
	return (
		<Pane ref={glide} data-testid="unfinished-lessons" {...rowMotion(leaving, false, "@container lh-card gap-4")}>
			<div ref={swap} data-teacher-target={`lesson:${newest.chatId}`} className="flex flex-col gap-4 @[480px]:flex-row @[480px]:items-end @[480px]:gap-x-6">
				<div className="flex min-w-0 flex-1 flex-col gap-4">
					<div className="flex flex-col gap-1">
						<TitleCell lesson={newest} actions={actions} big />
						<p data-testid="unfinished-left" className={cn("text-ui text-ink-2", space && "flex items-center gap-2")}>
							{space ? (
								<>
									<SpaceSquare color={space.color} />
									<span>{space.name ? `${space.name}, ${when}` : when}</span>
								</>
							) : (
								when
							)}
						</p>
					</div>
					{blocks && (
						<div className="flex flex-wrap items-center gap-x-3 gap-y-1.5">
							<StepBlocks done={blocks.done} total={blocks.total} label={blocksLabel(newest, blocks)} />
							<span aria-hidden className="font-count text-ink-2">
								{newest.problems ? problemsDone(blocks) : `${blocks.done} of ${blocks.total}`}
							</span>
						</div>
					)}
				</div>
				{/* More sits with the key, so the large title has the card's whole width. */}
				<div className="flex items-center justify-between gap-4">
					<MoreButton lesson={newest} actions={actions} className="lh-btn-flush visible shrink-0" />
					<Link to={lessonHref(newest.chatId)} data-testid="unfinished-key" className={cn("lh-btn shrink-0", main && MAIN_KEY)}>
						{keyLabel(newest)}
					</Link>
				</div>
			</div>
			<RenameFailed chatId={newest.chatId} actions={actions} />
			<LessonList name="unfinished" lessons={lessons} actions={actions} above={1} spaces={spaces} />
		</Pane>
	);
}
