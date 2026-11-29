import type { LessonProgress } from "@/shared/core";
import { ContinueCard } from "@/frontend/components/overview/continue-card";
import { InlineMath } from "@/frontend/components/overview/inline-math";
import { ROW, SpaceSquare, type LessonSpace } from "@/frontend/components/overview/lesson-rows";
import { STATUS_LEGEND } from "@/frontend/components/overview/overview-model";
import type { LessonActions } from "@/frontend/components/overview/use-lesson-actions";
import { Key } from "@/frontend/components/ui/key";
import { Pane } from "@/frontend/components/ui/pane";
import { ProgressBar } from "@/frontend/components/ui/progress-bar";
import { useFold } from "@/frontend/components/use-fold";
import { cn } from "@/frontend/lib/utils";
import type { TopicItem } from "./home-next-model";

const ROW_CLASS = "flex w-full flex-col gap-2 px-3 py-2 text-left";

/**
 * The blocks under Home's deadlines: the Continue card (unfinished lessons,
 * newest first) and the topics to WORK ON NEXT, across every open space. A
 * block with nothing to show folds away.
 */
export function HomeNext({
	unfinished,
	nowMs,
	actions,
	lessonSpaces,
	continueMain,
	topics,
	busyOn,
	onStudyTopic,
}: {
	unfinished: readonly LessonProgress[];
	nowMs: number;
	actions: LessonActions;
	lessonSpaces: ReadonlyMap<string, LessonSpace>;
	/** True when no card above has a bright main key. */
	continueMain: boolean;
	topics: readonly TopicItem[];
	/** The id of the lesson start in flight, if any. */
	busyOn: string | null;
	onStudyTopic: (spaceId: string, topicId: string) => void;
}) {
	// Keep the grid mounted while ContinueCard folds away when its last lesson leaves.
	const continueFold = useFold(unfinished.length > 0);
	if (!continueFold.mounted && topics.length === 0) return null;
	// Two blocks sit side by side from 700 points of room; one alone takes the row.
	return (
		<div className="grid gap-(--lh-gap) @[700px]/page:grid-cols-2 @[1100px]/page:col-span-2">
			<ContinueCard lessons={unfinished} nowMs={nowMs} actions={actions} main={continueMain} spaces={lessonSpaces} className="only:col-span-full" />
			{topics.length > 0 && (
				<Pane data-testid="today-work-on-next" className="lh-card only:col-span-full">
					<div className="lh-card-head">
						<h2 className="lh-card-title">Work on next</h2>
						<Key data-testid="today-topic-key" busy={busyOn === topics[0]!.topicId} disabled={busyOn !== null} onClick={() => onStudyTopic(topics[0]!.spaceId, topics[0]!.topicId)} className="shrink-0">
							Study
						</Key>
					</div>
					<ul className="-mx-3 flex flex-col gap-1">
						{topics.map((t) => (
							<li key={`${t.spaceId}:${t.topicId}`}>
								{/* Pressed while the lesson it starts is made and read (data-pending, as a link's page is). */}
								<button type="button" data-testid="today-topic-row" data-pending={busyOn === t.topicId || undefined} disabled={busyOn !== null} onClick={() => onStudyTopic(t.spaceId, t.topicId)} className={cn(ROW, ROW_CLASS)}>
									<span className="flex items-start gap-2.5">
										<SpaceSquare color={t.color} className="mt-[7px]" />
										<span className="min-w-0 flex-1 truncate text-item leading-snug text-ink">
											<InlineMath text={t.name} />
										</span>
										<span className="shrink-0 text-ui leading-snug text-ink-2">{STATUS_LEGEND.find((s) => s.key === t.status)?.label}</span>
									</span>
									<span className="flex pl-[22px]">
										<ProgressBar share={t.rate ?? 0} className="max-w-[240px] flex-1" />
									</span>
								</button>
							</li>
						))}
					</ul>
				</Pane>
			)}
		</div>
	);
}
