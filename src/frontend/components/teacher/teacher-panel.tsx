/**
 * The teacher's panel, opened and closed from the strip, and opened by a page
 * key that hands the teacher a line: it stays while the learner works on the
 * page, a lesson too. It runs from the top bar to the window's bottom, left
 * of the strip, pushing the page left to make room and covering it where
 * there is none; the learner drags its left edge. One head row
 * (panel-head.tsx), then Activity (teacher-activity.tsx): what the teacher
 * does and did. The learner types to the teacher on the Ask page, never here.
 */
import { useEffect, useLayoutEffect, useState } from "react";
import { BarWindow, observeBar } from "@/frontend/components/ui/bar-window";
import { ResizeHandle, usePaneWidth } from "@/frontend/components/ui/resize-handle";
import { stripWidth } from "@/frontend/components/strip/strip-dom";
import { TeacherActivity } from "./teacher-activity";
import { PanelHead } from "./panel-head";
import { PANEL_WIDTH, panelLayout, readDockPush } from "./dock-model";

/** The page's push while the panel is open (main's padding reads it). */
const PUSH_VAR = "--lh-dock-push";

export function TeacherPanel({
	name,
	state,
	onWhole,
}: {
	name: string;
	/** "closed" while it goes back into the strip. */
	state: "open" | "closed";
	/** Whether the open panel takes the whole window. */
	onWhole: (whole: boolean) => void;
}) {
	const [wanted, setWanted] = usePaneWidth("teacher", PANEL_WIDTH);
	const [{ width, whole }, setLayout] = useState({ width: wanted, whole: false });
	// Before paint, so the list is never sized to another box first.
	useLayoutEffect(() => {
		const measure = () => {
			// The strip keeps the window's right edge: the panel and the page share what is left of it.
			const room = window.innerWidth - stripWidth();
			const leftPush = readDockPush("--lh-left-dock-push");
			const page = (document.querySelector("main")?.getBoundingClientRect().width ?? window.innerWidth) - stripWidth() - leftPush;
			const layout = panelLayout(room, page, wanted);
			const whole = layout.width >= room;
			setLayout({ width: layout.width, whole });
			// On its way out it lets the page back at once.
			const open = state === "open";
			document.documentElement.style.setProperty(PUSH_VAR, `${open ? layout.push : 0}px`);
			onWhole(open && whole);
		};
		measure();
		// After layout, with the window's new size: a one-shot resize (zoom, a snap) can fire the
		// window's resize event before its width changes.
		const observer = new ResizeObserver(measure);
		observer.observe(document.documentElement);
		observeBar(observer);
		return () => observer.disconnect();
	}, [wanted, state, onWhole]);
	useEffect(() => () => void document.documentElement.style.removeProperty(PUSH_VAR), []);
	useEffect(() => () => onWhole(false), [onWhole]);
	return (
		<BarWindow right={stripWidth()} width={width} height={null} state={state} data-teacher-panel="" data-whole={whole || undefined} data-testid="teacher-panel" aria-label={name}>
			{/* Nothing to drag while it takes the whole window. */}
			{!whole && <ResizeHandle paneKey="teacher" width={width} bounds={PANEL_WIDTH} onWidth={setWanted} label={`Resize ${name}'s panel`} />}
			<PanelHead name={name} />
			<div data-testid="teacher-panel-body" className="flex min-h-0 flex-1 flex-col gap-[18px] px-[18px] pt-1.5 pb-[18px]">
				<TeacherActivity />
			</div>
		</BarWindow>
	);
}
