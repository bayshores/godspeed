import { Link } from "react-router";
import { AGENT_LABEL } from "@/frontend/components/agent-folder/agent-folder-model";
import { agoLabel } from "@/frontend/components/teacher/activity-model";
import { ASK_PAGE, askHref } from "@/frontend/components/teacher/ask-place";
import { chatState } from "@/frontend/components/teacher/asked-model";
import { useTeacher } from "@/frontend/components/teacher/teacher-context";
import { Pane } from "@/frontend/components/ui/pane";
import { useNow } from "@/frontend/components/use-now";
import { cn } from "@/frontend/lib/utils";

/**
 * THE ASK PAGE'S CHATS: a card as tall as its column with New chat in its
 * head, then every chat, scrolling inside the card, newest first, each on one line: its name (in
 * full under the pointer) and how long ago it was used.
 * The one on screen is marked; one the teacher works in says so, and one
 * whose teacher waits for the learner says "needs you". An agent's name shows
 * only when both agents have chats.
 */
export function AskChats({ shown }: { shown: string | null }) {
	const teacher = useTeacher();
	const now = useNow(true, 60_000);
	const list = teacher?.chats ?? [];
	const waits = teacher?.waiting.talk ?? [];
	const mixed = new Set(list.flatMap((c) => (c.agent ? [c.agent] : []))).size > 1;
	return (
		<Pane data-testid="ask-chats" className="lh-card min-h-0 flex-1">
			<div className="lh-card-head">
				<h2 className="lh-card-title">Chats</h2>
				<Link to={ASK_PAGE} data-testid="ask-new" aria-current={shown === null ? "page" : undefined} className="lh-btn shrink-0">
					New chat
				</Link>
			</div>
			{teacher?.chats?.length === 0 && <p className="text-ui text-ink-2">Your chats with {teacher.name} are kept here.</p>}
			<ul className="-mx-3 flex min-h-0 flex-1 flex-col gap-1 overflow-y-auto">
				{list.map((chat) => {
					const open = chat.id === shown;
					const state = chatState(chat, waits);
					return (
						<li key={chat.id}>
							<Link
								to={askHref(chat.id)}
								data-testid={open ? "ask-chat-open" : "ask-chat"}
								aria-current={open ? "page" : undefined}
								className={cn("lh-press lh-row flex items-baseline gap-3 px-3 py-2 text-ui hover:bg-tone", open && "bg-tone")}
							>
								{/* The agent stands after the cut name, so a long name never hides it. */}
								<span className="flex min-w-0 flex-1 items-baseline">
									<span className="min-w-0 truncate text-ink" title={chat.title}>
										{chat.title}
									</span>
									{mixed && chat.agent && <span className="shrink-0 text-ink-2">, {AGENT_LABEL[chat.agent]}</span>}
								</span>
								{state === "needs you" ? (
									<span className="shrink-0 bg-highlight px-1.5 text-ink">needs you</span>
								) : (
									<span className={cn("shrink-0 text-ink-2", !state && "font-count")}>{state ?? agoLabel(chat.updatedAt, now)}</span>
								)}
							</Link>
						</li>
					);
				})}
			</ul>
		</Pane>
	);
}
