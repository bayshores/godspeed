import type { TeacherApi } from "../src/frontend/components/teacher/teacher-context.ts";

/** A teacher that does nothing: the base each test changes a field or two of. */
export function teacherApi(over: Partial<TeacherApi> = {}): TeacherApi {
	return {
		name: "Ada",
		follow: false,
		setFollow: () => {},
		panelOpen: false,
		setPanelOpen: () => {},
		chats: [],
		waiting: { lessons: [], talk: null },
		canAsk: false,
		ask: () => {},
		asked: { rows: [], round: null, unsent: null, retry: () => {} },
		recent: [],
		doing: null,
		working: false,
		setLesson: () => {},
		go: () => {},
		slip: null,
		offer: null,
		held: false,
		spaceNameOf: () => null,
		...over,
	};
}
