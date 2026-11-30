/**
 * The teacher's panel: open or not. The strip and a page key that hands the
 * teacher a line open it; it closes by itself when a lesson reply starts or a
 * page that shows the teacher's work itself opens (panel-auto-model.ts).
 */
import { useEffect, useRef, useState } from "react";
import { panelCloses, type PanelSeen } from "./panel-auto-model";

/** `replying`: a reply is running in the open lesson, null with no lesson open. `ownBox`: the page has its own box for the teacher. */
export function useTeacherPanel(replying: boolean | null, ownBox: boolean) {
	const [open, setOpen] = useState(false);
	// What the first look shows is a start, not a change.
	const seen = useRef<PanelSeen | null>(null);
	useEffect(() => {
		const now = { replying, ownBox };
		if (seen.current && panelCloses(seen.current, now)) setOpen(false);
		seen.current = now;
	}, [replying, ownBox]);
	return { open, setOpen };
}
