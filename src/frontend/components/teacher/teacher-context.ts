/** The teacher's state, as the provider (teacher-provider.tsx) shares it. In
 *  its own file so parts the provider draws can read it without an import
 *  cycle. */
import { createContext, useContext } from "react";
import type { AgentAction, TalkChat } from "@/shared/core";
import type { AskedRow } from "./asked-model";
import type { AgentDoing } from "./follow-status";
import type { TimelineRow } from "./timeline-model";
import type { FollowSlip } from "./use-follow-slip";
import type { ReturnPlace } from "./use-tour";

export interface LessonPresence {
	/** A turn is in flight. */
	working: boolean;
	/** The learner has unsent text here: Follow stays on this lesson. */
	draft: boolean;
}

/** What the learner asked the teacher that no page on screen shows (Activity's "You asked"). */
export interface Asked {
	rows: readonly AskedRow[];
	/** The round of work under way and the chat it is for, oldest step first; null with none. */
	round: { chatId: string; rows: readonly TimelineRow[] } | null;
	/** The page keys' lines that could not be sent, oldest first, and the key that sends one again. */
	unsent: readonly string[];
	retry: (line: string) => void;
}

export interface TeacherApi {
	name: string;
	follow: boolean;
	setFollow: (on: boolean) => void;
	panelOpen: boolean;
	setPanelOpen: (open: boolean) => void;
	/** The Ask page's chats, newest first; null before the first read. */
	chats: readonly TalkChat[] | null;
	/** The chats whose teacher waits for the learner to allow something, oldest first: the
	 *  lessons', and the Ask page's. */
	waiting: { lessons: readonly string[]; talk: readonly string[] };
	/** The teacher can be handed a line by a page key (ask): its agent can run. */
	canAsk: boolean;
	/** A page key hands the teacher one line: a new chat is made for it and sent, and the panel
	 *  opens on Activity, which lists its steps and then its answer. */
	ask: (line: string) => void;
	asked: Asked;
	/** Newest first. */
	recent: AgentAction[];
	/** What the agent is doing now; null before the first read of the agent. */
	doing: AgentDoing | null;
	/** The agent works on anything, a reply on the Ask page too. */
	working: boolean;
	/** A lesson screen reports itself (null when it leaves). */
	setLesson: (p: LessonPresence | null) => void;
	/** Go to a change (the peek's or the slip's "Go to", a row of the slip's list or Recent): its
	 *  page now, whatever Follow waits for, then its item lit. */
	go: (action: AgentAction) => void;
	/** Where the learner was before Follow auto-moved the window; null if not moved. */
	returnTo: ReturnPlace | null;
	/** Return to `returnTo` and clear it. */
	goBack: () => void;
	/** Follow's slip at the page's foot while the teacher works; null while it does not show. */
	slip: FollowSlip | null;
	/** What "Go to" offers: a page the agent opened while the window held,
	 *  else with Follow off a fresh change on another page. */
	offer: AgentAction | null;
	/** The offer is a held open, shown with Follow on too. */
	held: boolean;
	/** A space's name by id (Recent rows name the space). */
	spaceNameOf: (id: string | null) => string | null;
}

export const TeacherContext = createContext<TeacherApi | null>(null);

/** The teacher's state; null outside the app shell (render tests, onboarding). */
export function useTeacher(): TeacherApi | null {
	return useContext(TeacherContext);
}
