/**
 * Space contracts.
 *
 * A space is one thing the learner is studying (a university course, a certification, a language). Each space owns:
 *  - its lessons (ChatRecord.spaceId),
 *  - its OWN knowledge graph (data/spaces/<id>/graph; reads may cross
 *    spaces, writes never do),
 *  - its files: copied into data/spaces/<id>/files, or found in a linked
 *    folder on the learner's computer,
 *  - a free-text description the learner writes.
 *
 * Lessons with no space use the shared graph (data/graph) — the
 * "No space" space (spaces are optional).
 *
 * Pure types + tiny pure helpers.
 */
import { isRecord, oneOf } from "../is-record.ts";
import type { ProblemPiece } from "../problem-piece.ts";

/** "study" files are turned into graph facts by the extraction pipeline;
 *  "info" files (syllabus, assignments) are never extracted — the teacher
 *  can only read them. */
type SpaceFileKind = "study" | "info";

/** Where a space file lives: "copied" = the app's own copy under
 *  data/spaces/<id>/files; "linked" = inside the space's linked folder
 *  (the learner's own folder, never written to). */
type SpaceFileOrigin = "copied" | "linked";

/** A file's pipeline state, shown as a badge.
 *  - pending: waiting for its turn (or a space-info file: nothing to do)
 *  - extracting: being turned into facts
 *  - waiting-approval: indexed locally for search (0 tokens), waiting for learner approval to build facts
 *  - ready: facts are in the space graph (or searchable only when factsSkipped is true, or info files)
 *  - failed: the last attempt failed (see `error`)
 *  - needs-whisper: a recording, but whisper.cpp/ffmpeg are not installed */
type SpaceFileStatus = "pending" | "extracting" | "waiting-approval" | "ready" | "failed" | "needs-whisper";

/** Installs the speech tool recordings need (whisper.cpp and ffmpeg). */
export const SPEECH_TOOL_INSTALL = "brew install whisper-cpp ffmpeg";

/** Most files a linked folder may contribute (a guard against linking a
 *  whole home directory by mistake). */
export const MAX_LINKED_FILES = 500;

/** What is wrong with a space's linked folder at its last scan:
 *  "missing" = not found (moved, renamed, drive unplugged);
 *  "not-responding" = there, but reading it timed out (Google Drive paused
 *  or offline), so nothing is taken as deleted;
 *  "empty" = there but showing no files (a synced folder starting up),
 *  so nothing is taken as deleted;
 *  "too-many-files" = only the first MAX_LINKED_FILES were added. */
export type FolderProblem = "missing" | "not-responding" | "empty" | "too-many-files";

/** A space's linked folder as its last scan saw it. */
export interface FolderStatus {
	problem: FolderProblem | null;
	/** When a scan last read the folder through (null: not since launch). */
	checkedAt: string | null;
	/** New files not added yet because they are still changing (downloading). */
	settling: number;
	/** Files in the folder that can't be read (absent when none). */
	skipped?: SkippedFiles;
}

/** A linked folder's files that can't be read: how many, a few names, and
 *  how many are Google Docs/Sheets/Slides links (their text is online). */
export interface SkippedFiles {
	count: number;
	examples: string[];
	google: number;
}

export interface SpaceFile {
	/** Stable id: "f_" + 12 hex. */
	id: string;
	origin: SpaceFileOrigin;
	/** Display name (the file's basename). */
	name: string;
	/** "copied": path relative to data/spaces/<id>/files.
	 *  "linked": path relative to the space's linkedFolder. */
	path: string;
	kind: SpaceFileKind;
	/** sha256 (hex, 16 chars) of the file's bytes when last processed —
	 *  a different fingerprint means the file changed and its facts are
	 *  rebuilt automatically. */
	contentFp: string;
	/** Cheap change pre-check for linked files: "<mtimeMs>:<size>" at the
	 *  last fingerprint (the 60 s folder scan only re-hashes on a change). */
	statSig?: string;
	/** The notes-source id its facts were born under in the space graph
	 *  (study files only). */
	sourceId?: string;
	status: SpaceFileStatus;
	error?: string;
	addedAt: string;
	/** Found by a later scan of its linked folder (not linked with the
	 *  folder, nor added by hand): shown as new for a few days. */
	foundByScan?: true;
	/** Its kind was set on purpose (Move to …, or a kind the agent gave
	 *  when adding or switching it): godspeed never sorts it by itself.
	 *  Every other file is sorted on its first read. */
	kindChosen?: true;
	/** The agent's first read found logistics, so godspeed switched this
	 *  file to space info by itself. */
	sortedAsInfo?: true;
	/** A recording whose lecture transcript is already in the space: that
	 *  file's id. It is not transcribed and has no facts of its own. */
	transcriptId?: string;
	/** A .tex file whose PDF (same name, same folder) is in the space: that
	 *  file's id. The PDF is read into facts and shown; the .tex is its
	 *  source. Set by the server whenever the file list changes. */
	pdfId?: string;
	/** Learner chose "Keep searchable only" (0 tokens); file stays study material without graph facts. */
	factsSkipped?: true;
}

/** A file that left the space (gone from its linked folder, or removed by
 *  hand), kept RECENT_CHANGE_DAYS for the Files page's Recent changes. */
export interface RemovedFile {
	/** The id it had. */
	id: string;
	name: string;
	/** ISO time it left. */
	at: string;
}

const DEADLINE_KINDS = ["exam", "homework", "quiz", "project", "interview"] as const;
export type DeadlineKind = (typeof DEADLINE_KINDS)[number];

export const isDeadlineKind = (v: unknown): v is DeadlineKind => oneOf(DEADLINE_KINDS, v) !== null;

/** One deadline of a space: added by the learner (Edit space) or by an
 *  teacher from the syllabus (add_space_deadline). Its topics are
 *  the topics with facts born in its files. */
export interface SpaceDeadline {
	/** "ddl_" + 12 hex. Deadlines upgraded from v2 exams keep their "exm_" id. */
	id: string;
	kind: DeadlineKind;
	/** "Midterm 1", "Homework 5". */
	name: string;
	/** The due day, YYYY-MM-DD (local wall clock, no time zone). */
	date: string;
	/** "HH:MM" 24h local wall clock. Absent = no time (due 23:59 that day). */
	time?: string;
	/** The space files (SpaceFile.id) it covers. */
	fileIds: string[];
	/** Files it doesn't cover, on purpose (Leave out, or the agent), so the
	 *  "before it, not on it" check stays quiet about them. */
	leftOutIds?: string[];
	/** Where the agent found what it covers ("2026-11-04 Midterm (practice exam).pdf"). */
	source?: string;
	/** The assignment itself (homework, project): the space file it is in. */
	assignmentFileId?: string;
	/** The assignment's problems, as the agent read them from its file.
	 *  The server keeps them on the assignment file and fills this in. */
	problems?: FileProblem[];
	/** What it is like ("What it's like.md", written by the teacher): the
	 *  space info file it is in. */
	aboutFileId?: string;
	done: boolean;
	/** ISO time it was ticked done. */
	doneAt?: string;
}

/** One numbered problem of a file. The learner works on it in a homework
 *  session; it is done once the teacher marks the learner's work right. */
export interface FileProblem {
	/** As the file numbers it ("Q1", "2b"); unique in its list. */
	number: string;
	/** A few words: "Largest step that converges". */
	title: string;
	/** The full problem text (markdown + LaTeX). */
	text: string;
	/** The page of the assignment file it is on; left out with a `piece`, whose first part names it. */
	page?: number;
	/** Where the problem is printed in the file, drawn instead of `text`. */
	piece?: ProblemPiece;
	done: boolean;
}

export type SignatureKind = "math" | "code" | "text";

/** The space's signature: one line that sums up the subject, set huge and
 *  dim on its Overview cover. "math" is LaTeX (no `$`), "code" a line of
 *  code, "text" anything else (a quote, a sequence, a date). */
export interface SpaceSignature {
	kind: SignatureKind;
	value: string;
}

/** Longest signature, in characters (one line on the cover). */
export const SIGNATURE_MAX = 60;

/** The subject icons a space can wear with the subject
 *  each stands for. A space without one shows "book-open". */
export const SPACE_ICONS = {
	cpu: "Computer science",
	code: "Programming",
	sigma: "Math",
	"chart-line": "Statistics",
	atom: "Physics",
	"flask-conical": "Chemistry",
	dna: "Biology",
	brain: "Psychology",
	landmark: "History",
	scale: "Law and politics",
	"trending-up": "Economics",
	globe: "Geography",
	languages: "Languages",
	"book-open": "Literature",
	palette: "Art",
	music: "Music",
} as const;

export type SpaceIcon = keyof typeof SPACE_ICONS;

/** A space's color: 1 to SPACE_COLOR_COUNT. */
export type SpaceColor = number;

/** The note on the cover: the teacher's two sentences on where the
 *  learner stands in the space and what's next (set_space_note). */
export interface SpaceNote {
	text: string;
	/** ISO time it was written. */
	at: string;
}

/** One round of the teacher reading a space's files: what it read and the
 *  deadlines added meanwhile. Open until `endedAt` is set. */
export interface SpaceWork {
	startedAt: string;
	endedAt?: string;
	/** Study files that finished in this round (read or failed), in order. */
	fileIds: string[];
	deadlineIds: string[];
}

/** A deadline with everything but its date. */
export interface WaitingDeadline {
	/** The id the deadline gets once it has a date. */
	id: string;
	name: string;
	aboutFileId?: string;
	fileIds: string[];
}

export interface SpaceRecord {
	/** "spc_" + base36 time + "_" + 8 hex ("cls_" on a space made before the rename). */
	id: string;
	name: string;
	/** The learner's own words about the space: level, notation, textbook,
	 *  what exams look like. Shown to the teacher on the space card. */
	description: string;
	createdAt: string;
	updatedAt: string;
	/** No tab, kept on disk. */
	closed: boolean;
	/** Absolute path of a folder on the learner's computer (optional). */
	linkedFolder?: string;
	files: SpaceFile[];
	/** Files that left in the last RECENT_CHANGE_DAYS, oldest first (absent
	 *  when none). */
	removedFiles?: RemovedFile[];
	/** The space's deadlines, soonest due first (absent on records that
	 *  never had one — absence reads as none). */
	deadlines?: SpaceDeadline[];
	signature?: SpaceSignature;
	icon?: SpaceIcon;
	color: SpaceColor;
	note?: SpaceNote;
	/** The learner's rules for lessons in this space (absent = none). */
	rules?: string[];
	/** The teacher's newest round of work here (absent = none to show). */
	lastWork?: SpaceWork;
	/** A deadline still waiting for its date (an upgraded prep that had
	 *  none). Adding the deadline with this id clears it. */
	waitingDeadline?: WaitingDeadline;
	/** Schema stamp — same lazy-v1 / honest-refusal contract as chats. */
	version?: number;
}

/** True when `date` is a real calendar date written YYYY-MM-DD. */
export function isCalendarDate(date: unknown): date is string {
	if (typeof date !== "string" || !/^\d{4}-\d{2}-\d{2}$/.test(date)) return false;
	const [y, m, d] = date.split("-").map(Number) as [number, number, number];
	const t = new Date(Date.UTC(y, m - 1, d));
	return t.getUTCFullYear() === y && t.getUTCMonth() === m - 1 && t.getUTCDate() === d;
}

/** True when `time` is a 24h clock time written HH:MM (00:00–23:59). */
export function isClockTime(time: unknown): time is string {
	return typeof time === "string" && /^([01]\d|2[0-3]):[0-5]\d$/.test(time);
}

/** When a deadline is due: its day and time, with no time meaning 23:59. */
export function deadlineDueAt(d: { date: string; time?: string }): { date: string; time: string } {
	return { date: d.date, time: d.time ?? "23:59" };
}

/** A space that looks to be missing a deadline (GET /api/deadlines `gaps`). The server made every
 *  word; the teacher's own line about it never comes here. */
export interface SpaceGap {
	spaceId: string;
	/** Answering (the quiet key) sends it back, so one gap is asked once. */
	key: string;
	title: string;
	line: string;
	/** The words of the key that waves it off. */
	answer: string;
	/** "Is it over?": the learner may close the space. */
	close: boolean;
	/** A rhythm gap only: the kind that came on a rhythm, the day the next one was expected, the
	 *  name it would have ("HW7") and the outline's name ("HW7?"). */
	kind?: DeadlineKind;
	day?: string;
	name?: string;
	label?: string;
}

/** A gap that came on a rhythm: drawn as an outline on its expected day, with its name. */
export type RhythmGap = SpaceGap & Required<Pick<SpaceGap, "kind" | "day" | "name" | "label">>;

export function isRhythmGap(gap: SpaceGap): gap is RhythmGap {
	return gap.kind !== undefined && gap.day !== undefined && gap.name !== undefined && gap.label !== undefined;
}

/** The gaps in a read of GET /api/deadlines; what is not a gap is left out. */
export function readGaps(value: unknown): SpaceGap[] {
	if (!Array.isArray(value)) return [];
	return value.filter((gap): gap is SpaceGap => {
		if (!isRecord(gap)) return false;
		return (
			isSpaceId(gap.spaceId) &&
			[gap.key, gap.title, gap.line, gap.answer].every((word) => typeof word === "string") &&
			typeof gap.close === "boolean" &&
			(gap.kind === undefined || isDeadlineKind(gap.kind)) &&
			(gap.day === undefined || isCalendarDate(gap.day)) &&
			[gap.name, gap.label].every((word) => word === undefined || typeof word === "string")
		);
	});
}

/** The list view: the record minus its file list, plus counts. */
export interface SpaceSummary {
	id: string;
	name: string;
	description: string;
	createdAt: string;
	updatedAt: string;
	closed: boolean;
	linkedFolder?: string;
	fileCount: number;
	/** When the newest file a folder scan found arrived. */
	lastFoundAt?: string;
	signature?: SpaceSignature;
	icon?: SpaceIcon;
	color: SpaceColor;
	note?: SpaceNote;
	/** Study files the teacher still has to read. */
	filesLeft: number;
	/** Files of the round under way that are finished; absent when none. */
	filesRead?: number;
}

const SPACE_ID = /^(spc|cls)_[A-Za-z0-9_-]+$/;

/** True when `id` looks like a space id (path-safe). */
export function isSpaceId(id: unknown): id is string {
	return typeof id === "string" && SPACE_ID.test(id);
}

/** File types the pipeline can turn into text. Plain text and code are
 *  read as they are; documents (PDF, Word, PowerPoint, EPUB) have their text
 *  pulled out and saved. A file with no extension is read as plain text
 *  when its bytes are text (the server checks). */
const TEXT_EXTENSIONS = [".md", ".markdown", ".txt", ".tex"] as const;
const CODE_EXTENSIONS = [
	".c", ".h", ".cpp", ".cc", ".hpp", ".py", ".java", ".js", ".jsx", ".ts", ".tsx", ".go", ".rs",
	".rb", ".swift", ".kt", ".cs", ".sql", ".sh", ".r", ".scala", ".hs", ".lua", ".php",
] as const;
const OFFICE_EXTENSIONS = [".docx", ".pptx"] as const;
const DOCUMENT_EXTENSIONS = [".pdf", ...OFFICE_EXTENSIONS, ".epub"] as const;
const TRANSCRIPT_EXTENSIONS = [".vtt", ".srt"] as const;
const RECORDING_EXTENSIONS = [".mp3", ".m4a", ".wav", ".mp4", ".mov"] as const;

/** Read as UTF-8 text, as they are. */
const PLAIN_TEXT_EXTENSIONS: readonly string[] = [...TEXT_EXTENSIONS, ...CODE_EXTENSIONS];

/** Every supported extension, for lists people and agents read. */
export const SUPPORTED_SPACE_FILE_EXTENSIONS: readonly string[] = [
	...PLAIN_TEXT_EXTENSIONS,
	...DOCUMENT_EXTENSIONS,
	...TRANSCRIPT_EXTENSIONS,
	...RECORDING_EXTENSIONS,
];

/** Lower-cased extension including the dot ("" when none). A dot followed
 *  by words and spaces ("cse29.site, Piazza feed (captured …)") is part of
 *  the name, not an extension. */
export function extensionOf(name: string): string {
	const dot = name.lastIndexOf(".");
	const slash = Math.max(name.lastIndexOf("/"), name.lastIndexOf("\\"));
	if (dot <= slash) return "";
	const ext = name.slice(dot).toLowerCase();
	return /^\.[a-z0-9]{1,10}$/.test(ext) ? ext : "";
}

function isRecordingFile(name: string): boolean {
	return (RECORDING_EXTENSIONS as readonly string[]).includes(extensionOf(name));
}

/** Captions (.srt / .vtt), read with their times. */
function isTranscriptFile(name: string): boolean {
	return (TRANSCRIPT_EXTENSIONS as readonly string[]).includes(extensionOf(name));
}

/** The lecture-audio side of a lecture: captions or a recording. */
export function isRecordingOrCaptions(name: string): boolean {
	return isRecordingFile(name) || isTranscriptFile(name);
}

/** One directory in a space's live folder tree (GET /api/spaces/:id/tree). */
export interface TreeDirNode {
	kind: "dir";
	name: string;
	relPath: string;
	children: TreeNode[];
}

/** One file in a space's live folder tree (linked folder file or copied space file). */
export interface TreeFileNode {
	kind: "file";
	name: string;
	relPath: string;
	/** Set for copied files; linked files join `linkedRoot` + `relPath`. */
	fullPath?: string | null;
	size: number;
	/** True when tracked by Godspeed as a study or info file. */
	supported: boolean;
	copied?: true;
	fileId?: string;
	spaceKind?: SpaceFileKind;
	status?: SpaceFileStatus;
	addedAt?: string;
	foundByScan?: true;
}

export type TreeNode = TreeDirNode | TreeFileNode;

/** GET /api/spaces/:id/tree. */
export interface SpaceTreeResponse {
	linkedRoot: string | null;
	tree: TreeNode[];
	copiedFiles: TreeFileNode[];
	truncated: boolean;
	maxEntries: number;
	readError?: string;
}

/** GET /api/spaces/:id/tree/preview. */
export type TreePreviewResponse =
	| { kind: "markdown" | "text"; name: string; modifiedAt: string; text: string }
	| { kind: "pdf"; name: string; modifiedAt: string; pageCount: number; aspect: number }
	| { kind: "binary"; name: string; modifiedAt: string; reason: string };


