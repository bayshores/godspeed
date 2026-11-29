import { useCallback, useEffect, useRef } from "react";
import { Link, useLocation, useNavigate, useParams } from "react-router";
import { DEFAULT_TEACHER_NAME } from "@/shared/core";
import { ASK_PAGE, askHref, todayAskChat, wantsAskResume } from "@/frontend/components/teacher/ask-place";
import { TalkChatView } from "@/frontend/components/teacher/talk-chat";
import { useTeacher } from "@/frontend/components/teacher/teacher-context";
import { hasBoxDraft } from "@/frontend/components/teacher/use-talk-box";
import { PixelIcon } from "@/frontend/components/ui/pixel-icon";
import { cn } from "@/frontend/lib/utils";
import { AskChats } from "./ask-chats";

/**
 * THE ASK PAGE: where the learner talks to the teacher outside a lesson. The
 * chats sit in a narrow side column and the chat on screen in the wide one,
 * its thread scrolling over the writing row at the window's foot. The address
 * names the chat; with none it is a new chat, which gets its address with its
 * first message. In a narrow window the chats show with a new chat only, and
 * a chat has a key back to them. Beside each other, the chats' card and the
 * chat start on one line and end on one, and the chat stands in the middle of
 * its room, as a lesson's page does. A new chat's field stands in the middle
 * of that room's height too.
 */
export function AskPage() {
	const { id } = useParams();
	const chatId = id ?? null;
	const location = useLocation();
	const teacher = useTeacher();
	const navigate = useNavigate();
	const onChat = useCallback((made: string) => void navigate(askHref(made), { replace: true }), [navigate]);
	// Arriving from another page resumes today's chat once chats load, unless the blank page holds a draft.
	const decided = useRef<string | null>(null);
	useEffect(() => {
		if (chatId !== null || !wantsAskResume(location.state) || !teacher?.chats) return;
		if (decided.current === location.key) return;
		decided.current = location.key;
		if (hasBoxDraft(null)) return;
		const today = todayAskChat(teacher.chats);
		if (today) void navigate(askHref(today), { replace: true });
	}, [chatId, location.key, location.state, teacher?.chats, navigate]);
	return (
		<div data-testid="ask-page" className="@container lh-page h-full pt-(--lh-gap) pb-[18px]">
			<h1 className="sr-only">Ask</h1>
			<div className="flex h-full min-h-0 flex-col gap-(--lh-gap) @[762px]:flex-row">
				<aside
					className={cn(
						"min-h-0 shrink-0 flex-col @[762px]:flex @[762px]:max-h-none @[762px]:w-[280px] @[1200px]:w-[340px]",
						chatId === null ? "flex max-h-[40%]" : "hidden",
					)}
				>
					<AskChats shown={chatId} />
				</aside>
				<section className="mx-auto flex min-h-0 w-full max-w-[820px] min-w-0 flex-1 flex-col">
					{chatId !== null && (
						<Link to={ASK_PAGE} data-testid="ask-back" className="lh-btn lh-btn-quiet lh-btn-flush mb-2 self-start @[762px]:hidden">
							<PixelIcon name="chevron" className="-scale-x-100" />
							Chats
						</Link>
					)}
					<TalkChatView chatId={chatId} chat={teacher?.chats?.find((c) => c.id === chatId) ?? null} onChat={onChat} name={teacher?.name ?? DEFAULT_TEACHER_NAME} />
				</section>
			</div>
		</div>
	);
}
