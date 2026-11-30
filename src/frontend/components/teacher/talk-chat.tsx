import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState, type ReactNode } from "react";
import type { AgentModels, ChatInput, TalkChat } from "@/shared/core";
import { useAgentFolderView } from "@/frontend/components/agent-folder/agent-folder-context";
import { useAgentModels } from "@/frontend/components/agent-folder/use-agent-models";
import { LoadFailed } from "@/frontend/components/load-failed";
import { AgentAtWork } from "@/frontend/components/lesson/agent-at-work";
import { AskShownContext } from "@/frontend/components/lesson/approval-card";
import { glideFrom } from "@/frontend/components/motion";
import { prefersReducedMotion, useArrivals, useLastWhileClosing } from "@/frontend/components/presence";
import type { AttachmentDraft } from "@/frontend/components/lesson/attachment-tray";
import { restoreUnsent } from "@/frontend/components/lesson/chat-helpers";
import { MessageAttachments } from "@/frontend/components/lesson/message-attachments";
import { useDesk } from "@/frontend/components/lesson/use-desk";
import { useLessonServer, type ChatRead } from "@/frontend/components/lesson/use-lesson-server";
import { useLessonWork } from "@/frontend/components/lesson/use-lesson-work";
import { QueuedSteersBody } from "@/frontend/components/queued-steers";
import { useChatSession } from "@/frontend/components/session";
import { visibleQueuedSteers } from "@/frontend/components/session-core";
import { useGuardedAction } from "@/frontend/components/use-guarded-action";
import { useServerResource } from "@/frontend/components/use-server-resource";
import { goLabel } from "@/frontend/components/top-bar/top-bar-model";
import { pastLabel } from "./tour";
import { jsonInit, send } from "@/frontend/lib/api";
import { cn } from "@/frontend/lib/utils";
import { ModelKey } from "./model-key";
import { makeChat, NOT_SENT } from "./new-chat";
import { SetupFoot, useAskable } from "./setup-foot";
import { everything, startersFor, type IdeaGroup } from "./starter-model";
import { asksDate, readEarlier, SKIP_LINE, talkError, talkLines } from "./talk-model";
import { useTeacher } from "./teacher-context";
import { TeacherThread, type ThreadLine } from "./teacher-thread";
import { TryAsking } from "./try-asking";
import { useIdeaFacts } from "./use-idea-facts";
import { useBox, type Box } from "./use-talk-box";
import { AFTER_GLIDE_MS, useCardAway, useThreadScroll } from "./use-thread-scroll";
import { WritingRow } from "./writing-row";

type TextInput = Extract<ChatInput, { type: "text" }>;

/**
 * THE ASK PAGE'S CHAT: godspeed's own chat with the teacher. A new chat (`chatId` null) is one
 * group in the middle of the room: the writing row, and under it "Try asking" with its lines for
 * the open space; the chat record is made on the first send, which names it, and the writing row
 * glides from the middle to the foot. A chat shows its thread (TeacherThread), the desk while a
 * reply is written, and the writing row pinned at the foot: the box, then Ideas, the chat's model,
 * Stop and Send on their own line. While the agent can't run, the setup line stands in the writing
 * row's place (SetupFoot) and "Try asking" waits, dim.
 */
export function TalkChatView({ chatId, chat, onChat, name }: {
	chatId: string | null;
	/** The shown chat's row in the list, for its model; null for a new chat or one not listed yet. */
	chat: TalkChat | null;
	/** A new chat was made: it is the one shown now. */
	onChat: (id: string) => void;
	name: string;
}) {
	// The first message of a chat made here, which the chat sends once it is shown. It is forgotten
	// once sent, so the chat opened again later does not send it again.
	const [first, setFirst] = useState<({ chatId: string } & First) | null>(null);
	const firstSent = useCallback(() => setFirst(null), []);
	// A model picked for a chat before the list says so.
	const [picked, setPicked] = useState<{ chatId: string; model: string } | null>(null);
	if (chatId === null)
		return (
			<NewChat
				name={name}
				onMade={(id, made, model) => {
					if (model) setPicked({ chatId: id, model });
					setFirst({ chatId: id, ...made });
					onChat(id);
				}}
			/>
		);
	const pick = (id: string) => {
		setPicked({ chatId, model: id });
		void setModel(chatId, id);
	};
	const model = picked?.chatId === chatId ? picked.model : (chat?.model ?? null);
	return <ChatRoom key={chatId} chatId={chatId} first={first?.chatId === chatId ? first : null} onFirstSent={firstSent} model={model} onModel={pick} name={name} />;
}

/** A failed pick only means the chat goes on with its model; the next pick tries again. */
async function setModel(chatId: string, model: string): Promise<void> {
	const { error } = await send(`/api/chats/${encodeURIComponent(chatId)}`, jsonInit("PATCH", { model }));
	if (error) console.error(`[ask page] setting the chat's model failed: ${error}`);
}

interface RoomProps {
	name: string;
}

/** A chat's first message, and where in the window its writing row stood when it was sent. */
interface First {
	input: TextInput;
	rowTop: number | null;
}

/** A chat's model, and the pick that changes it. */
interface ModelProps {
	model: string | null;
	onModel: (id: string) => void;
}

const sendInput = (text: string, files: AttachmentDraft["files"]): TextInput => ({ type: "text", text, ...(files.length > 0 ? { attachments: files.map((f) => f.attachment) } : {}) });

/** Sends what the box holds and empties it; the words and files come back when `go` says it did
 *  not take them. */
function takeBox(box: Box, go: (input: TextInput) => Promise<boolean>): void {
	const typed = box.text.trim();
	const files = box.files.files;
	if (!typed && files.length === 0) return;
	box.setText("");
	box.files.clear();
	void go(sendInput(typed, files)).then((taken) => {
		if (taken) return;
		box.setText((now) => restoreUnsent(typed, now));
		box.files.restore(files);
	});
}

function NewChat({ name, onMade }: RoomProps & { onMade: (id: string, first: First, model: string | null) => void }) {
	const box = useBox(null);
	// A pick for the chat this box makes is kept with the box, across a reload, and goes with its first message.
	const models = useAgentModels();
	const model = box.nextModel(models.agent);
	const pick = (id: string) => {
		if (models.agent) box.pickNext({ agent: models.agent, model: id });
	};
	const starters = startersFor(useIdeaFacts());
	const groups = useIdeaGroups();
	const off = useAskable() !== true;
	const action = useGuardedAction();
	const row = useRef<HTMLDivElement>(null);
	// Whether the chat was made.
	const make = (input: TextInput): Promise<boolean> =>
		action.run(async () => {
			const id = await makeChat(input.text, model);
			if (id === null) return NOT_SENT;
			box.pickNext(null);
			onMade(id, { input, rowTop: row.current?.getBoundingClientRect().top ?? null }, model);
			return null;
		});
	const sendLine = (line: string) => void make({ type: "text", text: line });
	// The lines scroll under the writing row when they outgrow the room, and reach 4 points past both sides, so an edge there is not cut.
	return (
		<div data-testid="talk-chat" className="flex min-h-0 flex-1 flex-col justify-center">
			<SetupFoot ref={row}>
				<WritingRow name={name} box={box} busy={false} error={action.error ? { text: action.error, onRetry: null } : null} ideas={null} model={<ModelKeyFor models={models} model={model} onModel={pick} />} onSend={() => takeBox(box, make)} onLine={sendLine} onStop={null} />
			</SetupFoot>
			<div className="-mx-1 min-h-0 overflow-y-auto px-1 pt-3 pb-1">
				<TryAsking starters={starters} groups={groups} off={off} onSend={sendLine} />
			</div>
		</div>
	);
}

/** The model key with the agent's list. A chat with no model of its own starts on the one the
 *  learner picked for the agent in Settings, else the agent's own default. */
function ModelKeyFor({ models: { agent, models }, model, onModel }: ModelProps & { models: AgentModels }) {
	const view = useAgentFolderView().view;
	const start = agent && view ? view.model[agent] : undefined;
	return <ModelKey models={models} current={model ?? start ?? null} onPick={onModel} />;
}

/** What a chat's read holds that the Ask page's chat draws from. */
type Read = Pick<ChatRead, "messages" | "turnInFlight"> & Partial<Pick<ChatRead, "turnError" | "turns" | "pricing" | "summarizeAt">> & { earlier?: unknown };

/** A chat just made here has nothing to read yet. */
const MADE: Read = { messages: [], turnInFlight: false };

function ChatRoom({ chatId, first, ...room }: RoomProps & ModelProps & { chatId: string; first: First | null; onFirstSent: () => void }) {
	const { value: read, error, reload } = useServerResource<Read>(`/api/chats/${encodeURIComponent(chatId)}`, { initial: first ? MADE : undefined });
	if (read ? !Array.isArray(read.messages) : error !== null) return <Room body={<LoadFailed message="This chat couldn't be opened." onRetry={() => void reload()} className="py-10" />} foot={null} />;
	if (!read) return <Room body={null} foot={null} />;
	return <Live chatId={chatId} read={read} first={first} {...room} />;
}

function Live({ chatId, read, first, onFirstSent, name, model, onModel }: RoomProps & ModelProps & { chatId: string; read: Read; first: First | null; onFirstSent: () => void }) {
	const box = useBox(chatId);
	const models = useAgentModels();
	const session = useChatSession({ chatId, initialMessages: read.messages, initialError: read.turnError, initiallyInFlight: read.turnInFlight });
	const { turnInFlight, stopTurn } = useLessonServer({ chatId, session, initiallyInFlight: read.turnInFlight, initialStats: read, initialJobs: [] });
	const work = useLessonWork(chatId, undefined);
	const busy = session.status === "submitted" || session.status === "streaming" || turnInFlight;
	const { desk, closing } = useDesk(session.messages, busy, work, name);
	const earlier = useMemo(() => readEarlier(read.earlier), [read.earlier]);
	const talk = talkLines(session.messages, earlier, session.status === "streaming");
	const arrive = useArrivals();
	// What the chat's first drawing holds stays at rest; a desk that opens later rises in.
	const [drawn, setDrawn] = useState(false);
	useEffect(() => setDrawn(true), []);
	const steers = visibleQueuedSteers(session.steerQueue, session.nativeMessages);
	const waiting = (busy || closing) && steers.length > 0 ? <QueuedSteersBody steers={steers} /> : null;

	const { send: sendInputNow, steer, clearError, resumeStream } = session;
	const go = useCallback((input: TextInput): Promise<boolean> => (busy ? steer(input.text) : sendInputNow(input)), [busy, steer, sendInputNow]);
	// The first message of a chat made here goes before the chat is first painted, so its plate
	// is there with no blank frame between.
	const sentFirst = useRef(false);
	useLayoutEffect(() => {
		if (!first || sentFirst.current) return;
		sentFirst.current = true;
		void sendInputNow(first.input);
		onFirstSent();
	}, [first, sendInputNow, onFirstSent]);
	const sendLine = (line: string) => void go({ type: "text", text: line });
	// The line that asks for a date holds the Skip key, once the reply and its desk are done.
	const skip = useLastWhileClosing(!busy && !closing && asksDate(session.messages) ? (talk.at(-1)?.key ?? null) : null);
	const off = useAskable() !== true;
	const under = (line: (typeof talk)[number]) => {
		if (skip.mounted && line.key === skip.shown) return <SkipKey fresh={drawn} leaving={skip.state === "closed"} off={off} onSkip={() => sendLine(SKIP_LINE)} />;
		return line.files.length > 0 ? <MessageAttachments parts={line.files} /> : undefined;
	};
	const lines = talk.map((line): ThreadLine => ({ key: line.key, who: line.who, text: line.text, writing: line.writing, under: under(line) }));
	const failure = session.error && !busy ? talkError(session.error.message) : null;
	const retry = failure?.retry;
	const error = failure && {
		text: failure.text,
		detail: session.error?.message,
		onRetry: retry === "again" ? () => void sendInputNow({ type: "continue" }) : retry === "read"
					? () => {
							clearError();
							resumeStream();
						}
					: null,
	};

	const scroller = useRef<HTMLDivElement>(null);
	const exchange = useRef<HTMLElement>(null);
	useThreadScroll(scroller, exchange, talk.filter((line) => line.who === "you").length);
	const cardAway = useCardAway(scroller, work.approvals);
	const glide = useCallback((card: HTMLElement) => card.scrollIntoView({ block: "nearest", behavior: prefersReducedMotion() ? "instant" : "smooth" }), []);

	const deskBlock = desk && (
		<DeskIn live={drawn} afterSend={talk.at(-1)?.who === "you"}>
			<div data-state={closing ? "closed" : "open"} inert={closing} className={cn("flex flex-col", closing && "lh-fade")}>
				<AgentAtWork chatId={chatId} head={desk.head} writing={desk.writing} work={desk.work} arrive={arrive} foot={waiting} paper={null} room={null} closing={closing} />
			</div>
		</DeskIn>
	);
	const used = talk.length > 0;
	const groups = useIdeaGroups();
	return (
		<AskShownContext.Provider value={glide}>
			<Room
				scroller={scroller}
				footFrom={first?.rowTop ?? null}
				body={<TeacherThread lines={lines} arrive={arrive} exchange={exchange} live={<>{deskBlock}{!desk && waiting}</>} />}
				over={
					<>
						{cardAway && <CardAway text={cardAway.text} onClick={() => glide(cardAway.card)} />}
						<GoTo />
					</>
				}
				foot={<WritingRow name={name} box={box} busy={busy} error={error} ideas={used ? groups : null} model={<ModelKeyFor models={models} model={model} onModel={onModel} />} onSend={() => takeBox(box, go)} onLine={sendLine} onStop={stopTurn} />}
			/>
		</AskShownContext.Provider>
	);
}

/** Under the teacher's question for a date: the lesson starts without one. It fades in with a reply
 *  that lands while the chat is shown (`fresh`). Leaving, it takes no room at once, so the glide to
 *  the line just sent aims right, and it fades where it stood. */
function SkipKey({ fresh, leaving, off, onSkip }: { fresh: boolean; leaving: boolean; off: boolean; onSkip: () => void }) {
	const [arrived] = useState(fresh);
	return (
		<div inert={leaving || off} className={cn("flex transition-opacity duration-(--lh-dur) ease-(--lh-ease-out)", off && "opacity-45", leaving && "relative -mt-2 h-0")}>
			<button type="button" data-testid="talk-skip" data-state={leaving ? "closed" : "open"} onClick={onSkip} className={cn("lh-btn", (arrived || leaving) && "lh-fade", leaving && "absolute top-2 left-0")}>
				{SKIP_LINE}
			</button>
		</div>
	);
}

function useIdeaGroups(): IdeaGroup[] {
	const facts = useIdeaFacts();
	return useMemo(() => everything(facts), [facts]);
}

/** The desk rises in when it opens while the chat is shown; under a line just sent, once the view
 *  has glided there. */
function DeskIn({ live, afterSend, children }: { live: boolean; afterSend: boolean; children: ReactNode }) {
	const [delay] = useState(live ? `${afterSend ? AFTER_GLIDE_MS : 0}ms` : null);
	return (
		<div className={cn("flex flex-col", delay && "lh-rise")} style={delay ? { animationDelay: delay } : undefined}>
			{children}
		</div>
	);
}

/** One row pinned over the writing row while a card waits out of view: the card's own sentence; a
 *  click glides back to the card. */
function CardAway({ text, onClick }: { text: string; onClick: () => void }) {
	return (
		<button type="button" data-testid="talk-card-away" onClick={onClick} className="lh-block-in lh-sheet lh-press mb-2 truncate px-3 py-2 text-left text-ui text-ink hover:bg-(--lh-key-hover)">
			{text}
		</button>
	);
}

/** The window stays on the Ask page while the teacher works elsewhere: what changed and a "Go to" key sit here. */
function GoTo() {
	const teacher = useTeacher();
	const offer = teacher?.offer ?? null;
	const label = teacher && goLabel({ following: teacher.follow, offer, held: teacher.held });
	if (!teacher || !offer || !label) return null;
	const summary = pastLabel(offer.label);
	return (
		<div data-testid="talk-go-row" className="lh-block-in mb-2 flex max-w-full items-center gap-3 self-start">
			<span title={summary} className="min-w-0 truncate text-ui text-ink-2">
				{summary}
			</span>
			<button type="button" data-testid="talk-go" onClick={() => teacher.go(offer)} className="lh-btn lh-btn-small shrink-0">
				{label}
			</button>
		</div>
	);
}

/** The chat's body: the scrolling room, anything pinned over the foot, and the foot. The foot of a
 *  chat just made glides down from `footFrom`, where it stood in the new chat. The room
 *  starts a card's top inset down, so its first line stands on the line of the chats' card's. Its
 *  words stand 12 points in from the column's left side, where a tile's words stand, so a tile that
 *  hangs out past them (a step at work, a card that waits, a row to press) ends on the column's side
 *  with the writing row. The room reaches 4 points past both sides, so an edge there is not cut. */
function Room({ body, over, foot, scroller, footFrom = null }: { body: ReactNode; over?: ReactNode; foot: ReactNode; scroller?: React.Ref<HTMLDivElement>; footFrom?: number | null }) {
	const footEl = useRef<HTMLDivElement>(null);
	// Where it stood is read once: the chat forgets its first message when it is sent.
	const [from] = useState(footFrom);
	useLayoutEffect(() => {
		const el = footEl.current;
		if (from !== null && el) glideFrom(el, from - el.getBoundingClientRect().top);
	}, [from]);
	return (
		<div data-testid="talk-chat" className="relative flex min-h-0 flex-1 flex-col">
			<div ref={scroller} data-testid="talk-thread" className="relative -mx-1 min-h-0 flex-1 overflow-y-auto pt-5 pr-1 pb-4 pl-4">
				{body}
			</div>
			{over}
			<SetupFoot ref={footEl}>{foot}</SetupFoot>
		</div>
	);
}

