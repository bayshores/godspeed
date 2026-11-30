import { deadlineStudyLabel, studyLabel, type DeadlineProgress } from "@/shared/core";
import { BIG_KEY, MAIN_KEY } from "@/frontend/components/ui/big-key";
import { homeworkStartId } from "@/frontend/components/study-page/use-lesson-start";
import { Key } from "@/frontend/components/ui/key";

/** The key that works on a homework or project. */
export function workLabel(name: string): string {
	return `Work on ${name}`;
}

/** The same key where the deadline's name is beside it. */
export const WORK_ON_IT = "Work on it";

/** Whether a deadline's Study key would open the lesson the Continue card above it opens
 *  (`continuing`), so the key is left out. */
export function studyIsAbove(deadline: Pick<DeadlineProgress, "continueStudy">, continuing: string | undefined): boolean {
	return continuing !== undefined && deadline.continueStudy?.chatId === continuing;
}

/**
 * A homework or project deadline's two keys, where its name is beside
 * them: Study first, in grey (gone once its date passed, as Study is), and
 * Work on it, filled. They are as wide as their words and one height; the
 * whole label, with the name and Study's topic count, is on hover.
 * Under a Continue card (`continuing`, the lesson it opens) both are grey,
 * and one that would open that lesson is left out. None once it is done.
 */
export function DeadlineKeys({
	deadline: d,
	busyOn,
	onStudy,
	onWork,
	continuing,
}: {
	deadline: Pick<DeadlineProgress, "id" | "name" | "done" | "daysUntil" | "continueStudy" | "continueHomework">;
	/** The id of the lesson start in flight, if any. */
	busyOn: string | null;
	onStudy: () => void;
	onWork: () => void;
	continuing?: string;
}) {
	const studies = d.daysUntil >= 0 && !studyIsAbove(d, continuing);
	const works = !(continuing && d.continueHomework === continuing);
	if (d.done || (!studies && !works)) return null;
	return (
		<div data-testid="deadline-keys" className="flex flex-wrap items-end justify-end gap-2.5">
			{studies && (
				<Key data-testid="deadline-study" title={deadlineStudyLabel(d.continueStudy, d.name)} busy={busyOn === d.id} disabled={busyOn !== null} onClick={onStudy} className={BIG_KEY}>
					<span className="min-w-0 truncate">{studyLabel(d.continueStudy)}</span>
				</Key>
			)}
			{works && (
				<Key data-testid="deadline-work" title={workLabel(d.name)} busy={busyOn === homeworkStartId(d.id)} disabled={busyOn !== null} onClick={onWork} className={continuing ? BIG_KEY : MAIN_KEY}>
					<span className="min-w-0 truncate">{WORK_ON_IT}</span>
				</Key>
			)}
		</div>
	);
}
