import { barWord } from "@/frontend/components/top-bar/bar-look";
import { followTitle } from "./follow";
import { useTeacher } from "./teacher-context";

/**
 * The panel's one head row, dark like the top bar: the teacher's name with a
 * square that breathes while the teacher works (the name then gives way to
 * "Working"), then Follow, held down while the window goes where the teacher
 * works. The strip beside it names the panel, and the strip that opened it
 * closes it.
 */
export function PanelHead({ name }: { name: string }) {
	const teacher = useTeacher();
	const working = !!teacher?.working;
	const words = working ? "Working" : name;
	return (
		<div className="relative z-10 flex h-12 shrink-0 items-center bg-bar pr-1 pl-[18px]">
			<span data-testid="teacher-panel-agent" title={words} className="flex min-w-0 flex-1 items-center gap-2.5 pr-2 text-left text-ui leading-5 text-bar-ink">
				<span aria-hidden className={working ? "ob-pulse size-2 shrink-0 bg-current" : "size-2 shrink-0 bg-current"} />
				<span key={words} data-state="open" className="lh-fade min-w-0 truncate">
					{words}
				</span>
			</span>
			{teacher && (
				<button
					type="button"
					data-testid={teacher.follow ? "follow-stop" : "follow-start"}
					aria-pressed={teacher.follow}
					title={followTitle(teacher.follow, name)}
					onClick={() => teacher.setFollow(!teacher.follow)}
					className={barWord(teacher.follow)}
				>
					{teacher.follow ? "Following" : "Follow"}
				</button>
			)}
		</div>
	);
}
