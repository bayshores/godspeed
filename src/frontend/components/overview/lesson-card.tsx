import { memo } from "react";
import type { LessonProgress } from "@/shared/core";
import { rowMotion } from "@/frontend/components/motion";
import { Pane } from "@/frontend/components/ui/pane";
import { LessonList } from "./lesson-rows";
import type { LessonActions } from "./use-lesson-actions";

/**
 * A DEADLINE'S LESSONS (its page, under the path, whose key opens the first),
 * each with its steps as blocks. `leaving`: it fades out with its last lesson
 * (useLastWhileClosing).
 */
export const LessonCard = memo(function LessonCard({
	lessons,
	actions,
	leaving = false,
}: {
	/** In the order shown. */
	lessons: readonly LessonProgress[];
	actions: LessonActions;
	leaving?: boolean;
}) {
	return (
		<Pane data-testid="deadline-lessons" {...rowMotion(leaving, false, "lh-card")}>
			<div className="lh-card-head">
				<h2 className="lh-card-title">Lessons</h2>
			</div>
			<LessonList name="deadline" lessons={lessons} actions={actions} />
		</Pane>
	);
});
