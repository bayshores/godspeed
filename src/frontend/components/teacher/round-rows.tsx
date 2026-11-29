import { useState } from "react";
import { CiteDialog } from "@/frontend/components/citations/cite-dialog";
import type { FileCite, PassageCite } from "@/frontend/components/citations/page-excerpt-model";
import { PixelIcon } from "@/frontend/components/ui/pixel-icon";
import { cn } from "@/frontend/lib/utils";
import type { StepLink } from "@/shared/core";
import { useTeacher } from "./teacher-context";
import type { TimelineRow } from "./timeline-model";

/** The teacher's words are in its screen's font, as the strip's and the panel's head are. */
export const ROUND_TYPE = "font-mono text-(length:--text-sm)";

/** The source pop-up's cite for a file read's link. */
function citeOf(link: StepLink): FileCite | PassageCite {
	return "passage" in link ? { fileId: link.fileId, passage: link.passage, name: link.name } : { kind: "file", fileId: link.fileId, range: link.range, name: link.name };
}

/** The source pop-up a file read's row opens. Its owner draws `dialog` where it outlives the rows. */
export function useStepCite() {
	const [cite, setCite] = useState<FileCite | PassageCite | null>(null);
	return { open: (link: StepLink) => setCite(citeOf(link)), dialog: <CiteDialog cite={cite} onClose={() => setCite(null)} /> };
}

/**
 * A round's rows, oldest first, as list items. A change is a key to its page
 * and a file read opens that passage in the source pop-up; the other rows are
 * words. With `writing`, the last row is what the teacher does now and its
 * pencil writes; the rows before it are done. `onLink` opens a file read
 * (useStepCite).
 */
export function RoundRows({ rows, writing, testid, rowClass, onLink }: { rows: readonly TimelineRow[]; writing: boolean; testid: string; rowClass: string; onLink: (link: StepLink) => void }) {
	const go = useTeacher()?.go;
	return (
		<>
			{rows.map((row, i) => {
				const opens = row.kind === "change" || !!row.link;
				const now = writing && i === rows.length - 1;
				const inside = (
					<>
						{now ? <PixelIcon name="pencil-small" className="ob-pulse" /> : <PixelIcon name="check" size={10} />}
						<span className="min-w-0 flex-1 break-words">{row.text}</span>
						{opens && <PixelIcon name="chevron" />}
					</>
				);
				return (
					<li key={row.id} data-now={now || undefined} className={now ? "text-bar-ink" : "text-muted-foreground"}>
						{opens ? (
							<button
								type="button"
								data-testid={testid}
								onClick={() => {
									if (row.kind === "change") go?.(row.action);
									else if (row.link) onLink(row.link);
								}}
								className={cn(rowClass, ROUND_TYPE, "lh-press hover:bg-bar-ink/10 hover:text-bar-ink")}
							>
								{inside}
							</button>
						) : (
							<div data-testid={testid} className={cn(rowClass, ROUND_TYPE)}>
								{inside}
							</div>
						)}
					</li>
				);
			})}
		</>
	);
}
