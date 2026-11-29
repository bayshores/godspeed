import { useCallback, useMemo, useRef, useState } from "react";
import { riseMotion, rowMotion } from "@/frontend/components/motion";
import { useLastWhileClosing, useListMotion, type Moves } from "@/frontend/components/presence";
import { PixelIcon } from "@/frontend/components/ui/pixel-icon";
import { readBase64 } from "@/frontend/lib/read-base64";
import { cn } from "@/frontend/lib/utils";
import { ATTACHMENT_ACCEPT, MAX_ATTACHMENTS, attachmentType, isPdfType, pickAttachments, type ChatAttachment } from "@/shared/core";

/**
 * The files waiting in a message box (a lesson's, a cheat sheet's and the
 * Study page's): paste, drop or "Add pictures or PDFs" add them,
 * small chips show them above the text, and the send carries them.
 */

interface DraftFile {
	id: string;
	attachment: ChatAttachment;
}

export interface AttachmentDraft {
	files: readonly DraftFile[];
	/** Why the last file was refused, until the next change. */
	error: string | null;
	add: (files: readonly File[]) => void;
	remove: (id: string) => void;
	clear: () => void;
	/** Puts back files a refused send took, ahead of any added since. */
	restore: (files: readonly DraftFile[]) => void;
}

let draftSeq = 0;

/** Waiting files by box, for this app run: leaving a lesson and coming back
 *  keeps them. Never stored on disk (they can be large); a reload drops them. */
const waitingFiles = new Map<string, DraftFile[]>();

/** Whether a keyed box currently holds any waiting files. */
export function hasWaitingFiles(key: string): boolean {
	return (waitingFiles.get(key)?.length ?? 0) > 0;
}

/** `key` names the box (a lesson's writing box), so its files outlive
 *  the box's component. Without one they live and go with it. */
export function useAttachmentDraft(key?: string): AttachmentDraft {
	const [files, showFiles] = useState(() => (key && waitingFiles.get(key)) || []);
	const filesRef = useRef(files);
	const [error, setError] = useState<string | null>(null);
	// Files still being read count toward the limit; a clear drops reads in flight.
	const countRef = useRef(files.length);
	const generationRef = useRef(0);

	// The store is written at once, so a send that settles after the box
	// is gone (an answer) still clears or keeps its files.
	const setFiles = useCallback(
		(next: (prev: DraftFile[]) => DraftFile[]) => {
			const value = next(filesRef.current);
			filesRef.current = value;
			if (key) {
				if (value.length > 0) waitingFiles.set(key, value);
				else waitingFiles.delete(key);
			}
			showFiles(value);
		},
		[key],
	);

	const add = useCallback((incoming: readonly File[]) => {
		const { accepted, refusal } = pickAttachments(countRef.current, incoming);
		setError(refusal);
		if (accepted.length === 0) return;
		countRef.current += accepted.length;
		const generation = generationRef.current;
		void Promise.allSettled(accepted.map(readBase64)).then((results) => {
			if (generation !== generationRef.current) return;
			const read: DraftFile[] = [];
			results.forEach((result, i) => {
				const file = accepted[i]!;
				if (result.status === "fulfilled") {
					read.push({
						id: `f${draftSeq++}`,
						attachment: { name: file.name, mimeType: attachmentType(file.name, file.type), data: result.value },
					});
				} else {
					countRef.current -= 1;
					setError(`Can't read ${file.name}.`);
				}
			});
			setFiles((prev) => [...prev, ...read]);
		});
	}, [setFiles]);

	const remove = useCallback((id: string) => {
		countRef.current -= 1;
		setFiles((prev) => prev.filter((f) => f.id !== id));
		setError(null);
	}, [setFiles]);

	const clear = useCallback(() => {
		countRef.current = 0;
		generationRef.current += 1;
		setFiles(() => []);
		setError(null);
	}, [setFiles]);

	const restore = useCallback((back: readonly DraftFile[]) => {
		const kept = back.slice(0, Math.max(0, MAX_ATTACHMENTS - countRef.current));
		countRef.current += kept.length;
		setFiles((prev) => [...kept, ...prev]);
	}, [setFiles]);

	return useMemo(() => ({ files, error, add, remove, clear, restore }), [files, error, add, remove, clear, restore]);
}

/** Paste and drop handlers for the form that holds the box. */
export function attachmentInputProps(draft: AttachmentDraft) {
	return {
		onPaste: (e: React.ClipboardEvent) => {
			const files = Array.from(e.clipboardData.files);
			if (files.length === 0) return;
			e.preventDefault();
			draft.add(files);
		},
		onDragOver: (e: React.DragEvent) => {
			if (e.dataTransfer.types.includes("Files")) e.preventDefault();
		},
		onDrop: (e: React.DragEvent) => {
			const files = Array.from(e.dataTransfer.files);
			if (files.length === 0) return;
			e.preventDefault();
			draft.add(files);
		},
	};
}

/** The waiting files above the text, each with "Remove", and the last refusal. A file added steps in,
 *  one removed fades out in its place, and the tray goes once what it held has. */
export function AttachmentTray({ draft }: { draft: AttachmentDraft }) {
	const chips = useListMotion(useMemo(() => draft.files.map((f) => ({ key: f.id, file: f })), [draft.files]));
	const refusal = useLastWhileClosing(draft.error || null);
	if (chips.length === 0 && !refusal.mounted) return null;
	return (
		<div data-testid="attachment-tray" className="flex shrink-0 flex-col gap-2 pt-3">
			{chips.length > 0 && (
				<div className="flex flex-wrap gap-2">
					{chips.map(({ item: { file: f }, ...moves }) => (
						<DraftChip key={f.id} file={f.attachment} {...moves} onRemove={() => draft.remove(f.id)} />
					))}
				</div>
			)}
			{/* Not ErrorLine: this line comes in with the box, and ErrorLine keeps words that are there at its first drawing still. */}
			{refusal.mounted && (
				<p key={refusal.shown} data-testid="attachment-error" {...riseMotion(refusal.state, "text-ui text-ink-2")}>
					{refusal.shown}
				</p>
			)}
		</div>
	);
}

/** One waiting file: a picture's small preview, the file's name, "Remove". */
function DraftChip({ file, leaving, joined, onRemove }: Moves & { file: ChatAttachment; onRemove: () => void }) {
	const pdf = isPdfType(file.mimeType);
	return (
		<div data-testid={pdf ? "draft-pdf" : "draft-image"} {...rowMotion(leaving, joined, cn("flex h-[47px] max-w-72 items-center gap-1.5 overflow-hidden lh-well lh-notch pr-1.5", pdf && "pl-3"))}>
			{!pdf && (
				<img src={`data:${file.mimeType};base64,${file.data}`} alt="" className="size-11 shrink-0 object-cover" />
			)}
			<span className="min-w-0 truncate text-ui text-ink" title={file.name}>{file.name}</span>
			<button type="button" aria-label={`Remove ${file.name}`} onClick={onRemove} className="lh-btn lh-btn-small lh-btn-quiet shrink-0">
				Remove
			</button>
		</div>
	);
}

/** "Add pictures or PDFs": opens the file picker. A plus glyph in the writing row (`glyph`), else the word as a plate. */
export function AttachButton({ draft, glyph }: { draft: AttachmentDraft; glyph?: boolean }) {
	const inputRef = useRef<HTMLInputElement>(null);
	return (
		<>
			<input
				ref={inputRef}
				type="file"
				multiple
				hidden
				accept={ATTACHMENT_ACCEPT}
				data-testid="attachment-input"
				onChange={(e) => {
					draft.add(Array.from(e.target.files ?? []));
					e.target.value = "";
				}}
			/>
			{glyph ? (
				<button type="button" data-testid="attach-button" aria-label="Add pictures or PDFs" title="Add pictures or PDFs" onClick={() => inputRef.current?.click()} className="lh-press grid size-8 shrink-0 place-items-center text-ink-2 hover:text-ink">
					<PixelIcon name="plus" />
				</button>
			) : (
				<button type="button" data-testid="attach-button" onClick={() => inputRef.current?.click()} className="lh-btn shrink-0">
					Add pictures or PDFs
				</button>
			)}
		</>
	);
}
