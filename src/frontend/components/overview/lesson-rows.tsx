import { useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { Link } from "react-router";
import { isImeComposing, type LessonProgress, type SpaceColor } from "@/shared/core";
import { cn } from "@/frontend/lib/utils";
import { rowMotion, useRowSlide } from "@/frontend/components/motion";
import { useListMotion, type Moves } from "@/frontend/components/presence";
import { spaceColorVar } from "@/frontend/components/space-color";
import { UNFINISHED_SHOWN, shownRows, stepBlocks } from "./lesson-record-model";
import { lessonHref, problemsDone } from "./overview-model";
import { OUTCOME_BG } from "./styles";
import type { LessonActions } from "./use-lesson-actions";
import { ErrorLine } from "@/frontend/components/error-line";

/** A row that opens its lesson: lit under the mouse, under the focus and while its menu is open. */
export const ROW = "lh-press lh-row group relative hover:bg-tone has-[:focus-visible]:bg-tone";

/** Steps (or a homework's problems) as the page's 12-point blocks: done ones inked, the rest
 *  dim. With no label the words beside them say it. */
export function StepBlocks({ done, total, label }: { done: number; total: number; label?: string }) {
	return (
		<span {...(label ? { role: "img", "aria-label": label } : { "aria-hidden": true })} data-testid="step-blocks" className="flex flex-wrap gap-[3px]">
			{Array.from({ length: total }, (_, i) => (
				<span key={i} className={cn("size-3 shrink-0", i < done ? "bg-ink" : "bg-(--border)")} />
			))}
		</span>
	);
}

/** What an unfinished lesson's blocks count, in words. */
export function blocksLabel(lesson: Pick<LessonProgress, "problems">, blocks: { done: number; total: number }): string {
	return lesson.problems ? problemsDone(blocks) : `Step ${blocks.done} of ${blocks.total}`;
}

/** The lesson's title as a link; a text field in its place while it is renamed. In a row the
 *  link's ::after covers the row, so a click anywhere opens it; `big`, at the Continue card's
 *  top, the link is the words alone. */
export function TitleCell({ lesson, actions, big = false, className }: { lesson: LessonProgress; actions: LessonActions; big?: boolean; className?: string }) {
	const size = big ? "text-ask leading-ask" : "text-item leading-snug";
	if (actions.renamingId === lesson.chatId) {
		return <RenameField title={lesson.title} className={big ? size : undefined} onCommit={(next) => actions.commitRename(lesson, next)} onCancel={actions.cancelRename} />;
	}
	return (
		<Link
			to={lessonHref(lesson.chatId)}
			data-testid="lesson-row"
			title={lesson.title}
			className={cn("min-w-0 text-ink", size, big ? "line-clamp-2 hover:underline" : "after:absolute after:inset-0", className)}
		>
			{lesson.title}
		</Link>
	);
}

/** More: nothing at rest, there while the mouse or the focus is on the row or its menu is open. */
export function MoreButton({ lesson, actions, className }: { lesson: LessonProgress; actions: LessonActions; className?: string }) {
	const open = actions.menuId === lesson.chatId;
	return (
		<button
			type="button"
			aria-label={`More for ${lesson.title}`}
			aria-haspopup="menu"
			aria-expanded={open}
			data-testid="lesson-row-menu"
			onClick={(e) => actions.onMenu(e.currentTarget, lesson.chatId)}
			className={cn("lh-btn lh-btn-small lh-btn-quiet relative z-10 group-hover:visible group-focus-within:visible", !open && "invisible", className)}
		>
			More
		</button>
	);
}

/** Under a lesson whose rename the server refused. */
export function RenameFailed({ chatId, actions, className }: { chatId: string; actions: LessonActions; className?: string }) {
	return <ErrorLine error={actions.renameFailedId === chatId ? "Couldn't rename the lesson." : null} data-testid="lesson-rename-failed" className={cn("text-ui text-ans-wrong", className)} />;
}

/** A list's lessons keyed for useListMotion, which holds a deleted or moved one while it fades out. */
export const lessonItems = (lessons: readonly LessonProgress[]) => lessons.map((lesson) => ({ key: lesson.chatId, lesson }));

/** The row's shell: lit while its menu is open; a failed rename says so under it. */
function RowShell({ lesson, actions, leaving, joined, itemClass, className, children }: Moves & { lesson: LessonProgress; actions: LessonActions; itemClass?: string; className: string; children: ReactNode }) {
	return (
		<li {...rowMotion(leaving, joined, itemClass)}>
			<div data-teacher-target={`lesson:${lesson.chatId}`} className={cn(ROW, className, actions.menuId === lesson.chatId && "bg-tone")}>
				{children}
			</div>
			<RenameFailed chatId={lesson.chatId} actions={actions} className="col-span-full px-3 pt-1 pb-2" />
		</li>
	);
}

/** The Lessons list's columns: the day, the title, More and the answers. Each row takes them
 *  from the list, so every title starts at one edge and every run of answers ends at one. */
export const FINISHED_LIST = "grid grid-cols-[auto_minmax(0,1fr)_auto_auto] gap-x-4 gap-y-0.5";

/**
 * A FINISHED LESSON (the Lessons sheet): the day where it changes from the
 * row above, the title on one line, and a square per graded answer at the
 * row's end.
 */
export function FinishedRow({ lesson: l, day, actions, ...moves }: Moves & { lesson: LessonProgress; day: string | null; actions: LessonActions }) {
	return (
		<RowShell lesson={l} actions={actions} {...moves} itemClass="col-span-full grid grid-cols-subgrid" className="col-span-full grid h-10 grid-cols-subgrid items-center px-3">
			<span className="font-count text-ink-2">{day}</span>
			<TitleCell lesson={l} actions={actions} className="truncate" />
			<MoreButton lesson={l} actions={actions} />
			{l.answered > 0 ? (
				<span role="img" aria-label={`${l.right} of ${l.answered} right`} className="flex gap-[3px] justify-self-end">
					{l.answers.map((a) => (
						<span key={a.toolCallId} data-outcome={a.outcome} className={cn("size-3 shrink-0", OUTCOME_BG[a.outcome])} />
					))}
				</span>
			) : (
				<span />
			)}
		</RowShell>
	);
}

/** A lesson's space name and colour, shown on Home where lessons span spaces. */
export interface LessonSpace {
	name: string | null;
	color: SpaceColor | undefined;
}

/** A space's colour square; grey for a lesson with no space. */
export function SpaceSquare({ color, className }: { color: SpaceColor | undefined; className?: string }) {
	return <span aria-hidden className={cn("size-2.5 shrink-0", className)} style={{ background: color ? spaceColorVar(color) : "var(--border)" }} />;
}

/**
 * AN UNFINISHED LESSON as a row of a card: the title, then its steps as
 * blocks, or its problems when it has some (a homework, a lesson on files).
 */
function UnfinishedRow({ lesson: l, space, actions, ...moves }: Moves & { lesson: LessonProgress; space?: LessonSpace; actions: LessonActions }) {
	const blocks = stepBlocks(l);
	return (
		<RowShell lesson={l} actions={actions} {...moves} className="grid grid-cols-[minmax(0,1fr)_auto] items-start gap-x-1 gap-y-2 px-3 py-2">
			<span className="flex min-w-0 items-start gap-2.5">
				{space && <SpaceSquare color={space.color} className="mt-[7px]" />}
				<span className="flex min-w-0 flex-1 flex-col gap-0.5">
					<TitleCell lesson={l} actions={actions} className="line-clamp-2" />
					{space?.name && <span className="truncate text-ui text-ink-2">{space.name}</span>}
				</span>
			</span>
			<MoreButton lesson={l} actions={actions} className="-my-0.5" />
			{blocks && (
				<span className={cn("col-span-2 flex", space && "pl-[22px]")}>
					<StepBlocks done={blocks.done} total={blocks.total} label={blocksLabel(l, blocks)} />
				</span>
			)}
		</RowShell>
	);
}

/**
 * A card's lessons as rows, in the order given, with "Show all" for the rest. The first `above`
 * of them are drawn by the card itself, over the list, and count towards how many show. `name`
 * starts the "Show all" test id.
 */
export function LessonList({
	name,
	lessons,
	actions,
	above = 0,
	spaces,
}: {
	name: "unfinished" | "deadline";
	lessons: readonly LessonProgress[];
	actions: LessonActions;
	above?: number;
	spaces?: ReadonlyMap<string, LessonSpace>;
}) {
	const [shownAll, setShownAll] = useState(false);
	const { rows, showAll } = useMemo(() => shownRows(lessons, UNFINISHED_SHOWN, shownAll), [lessons, shownAll]);
	// Every lesson is seen, so the rows "Show all" uncovers are simply there.
	const held = useListMotion(
		useMemo(() => lessonItems(rows.slice(above)), [rows, above]),
		{ seen: lessons.map((l) => l.chatId) },
	);
	// A row that moved up to the card's top shows there, so it does not also fade out here.
	const top = lessons.slice(0, above);
	const listed = held.filter(({ item }) => !top.some((l) => l.chatId === item.key));
	const list = useRef<HTMLUListElement>(null);
	useRowSlide(list, listed.map(({ item }) => item.key).join(" "));
	return (
		<>
			{listed.length > 0 && (
				<ul ref={list} className="-mx-3 flex flex-col gap-1">
					{listed.map(({ item, ...moves }) => (
						<UnfinishedRow key={item.key} lesson={item.lesson} space={spaces?.get(item.key)} actions={actions} {...moves} />
					))}
				</ul>
			)}
			{showAll !== null && (
				<button type="button" data-testid={`${name}-show-all`} onClick={() => setShownAll(true)} className="lh-btn lh-btn-quiet lh-btn-flush self-start">
					Show all {showAll}
				</button>
			)}
		</>
	);
}

/** The title as a text field: everything selected on entry, Enter or
 *  leaving the field saves, Esc discards. */
function RenameField({ title, className, onCommit, onCancel }: { title: string; className?: string; onCommit: (next: string) => void; onCancel: () => void }) {
	const [draft, setDraft] = useState(title);
	const inputRef = useRef<HTMLInputElement | null>(null);
	useEffect(() => {
		inputRef.current?.focus();
		inputRef.current?.select();
	}, []);
	return (
		<input
			ref={inputRef}
			value={draft}
			spellCheck={false}
			onChange={(e) => setDraft(e.target.value)}
			onBlur={() => onCommit(draft)}
			onKeyDown={(e) => {
				if (e.key === "Enter" && !isImeComposing(e)) e.currentTarget.blur();
				if (e.key === "Escape") {
					e.stopPropagation(); // discard, not also the page's Esc chain
					onCancel();
				}
			}}
			aria-label="Rename lesson"
			data-testid="lesson-rename-input"
			className={cn("lh-well relative z-10 w-full min-w-0 px-2 py-1 text-item text-ink outline-none", className)}
		/>
	);
}
