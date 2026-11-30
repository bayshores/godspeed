/**
 * When the teacher's panel closes by itself (use-teacher-panel.ts): when a
 * lesson reply starts, and when a page that shows the teacher's work itself
 * (a lesson, a cheat sheet, the Ask page) opens. It never opens by itself.
 */
export interface PanelSeen {
	/** A lesson reply is running; null while no lesson is open. */
	replying: boolean | null;
	/** The page has its own box for the teacher. */
	ownBox: boolean;
}

/** Only a change counts: a reply already running, or such a page already open, leaves a panel the learner opened alone. */
export function panelCloses(before: PanelSeen, now: PanelSeen): boolean {
	const replyStarted = before.replying === false && now.replying === true;
	const boxPageOpened = !before.ownBox && now.ownBox;
	return replyStarted || boxPageOpened;
}
