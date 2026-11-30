import { useEffect, useMemo, useState } from "react";
import type { TreePreviewResponse } from "@/shared/core";
import { MessageResponse } from "@/frontend/components/ai-elements/message";
import { CopyButton } from "@/frontend/components/copy-button";
import { ErrorLine } from "@/frontend/components/error-line";
import { LoadingLine } from "@/frontend/components/loading";
import { SMALL_BTN } from "@/frontend/components/ui/card-parts";
import { Segmented } from "@/frontend/components/ui/segmented";
import { useServerResource } from "@/frontend/components/use-server-resource";
import { treePdfPageUrl, treePreviewUrl } from "./space-tree-api";

const MD_MODES = [
	{ value: "rendered", label: "Preview" },
	{ value: "raw", label: "Raw" },
] as const;

/**
 * Live inline preview for a file selected in the File Tree: rendered Markdown
 * (with Raw toggle), plain text/code with Copy, page-by-page PDF rendered by
 * gs-pdf, or a clean fallback note for binary/media files. Uses
 * `useServerResource` so switching files clears stale content and edits on
 * disk or SSE reconnects refresh automatically.
 */
export function FilePreview({
	spaceId,
	target,
}: {
	spaceId: string;
	target: { path?: string; fileId?: string };
}) {
	const url = treePreviewUrl(spaceId, target);
	const on = useMemo(
		() => ({
			"folder-tree-changed": (e: { spaceId: string }) => e.spaceId === spaceId,
			"spaces-changed": true as const,
		}),
		[spaceId],
	);
	const { value: preview, error } = useServerResource<TreePreviewResponse>(url, { on });
	const [mdMode, setMdMode] = useState<"rendered" | "raw">("rendered");
	const [page, setPage] = useState(1);

	useEffect(() => {
		setPage(1);
		setMdMode("rendered");
	}, [url]);

	if (!preview && !error) {
		return <LoadingLine className="py-4 text-ui" />;
	}
	if (error) {
		return <ErrorLine error={error} data-testid="file-preview-error" className="text-ui text-ans-wrong" />;
	}
	if (!preview) return null;

	if (preview.kind === "binary") {
		return (
			<div data-testid="file-preview-binary" className="lh-well lh-notch px-4 py-5 text-ui text-ink-2">
				{preview.reason}
			</div>
		);
	}

	if (preview.kind === "pdf") {
		const clamped = Math.min(Math.max(1, page), Math.max(1, preview.pageCount));
		const src = treePdfPageUrl(spaceId, target, clamped, preview.modifiedAt);
		return (
			<div data-testid="file-preview-pdf" className="flex flex-col gap-3">
				<div className="flex flex-wrap items-center justify-between gap-2">
					<span className="font-count text-ink-2 tabular-nums">
						Page {clamped} of {preview.pageCount}
					</span>
					{preview.pageCount > 1 && (
						<div className="flex items-center gap-2">
							<button
								type="button"
								data-testid="file-preview-pdf-prev"
								disabled={clamped <= 1}
								onClick={() => setPage((p) => Math.max(1, p - 1))}
								className={SMALL_BTN}
							>
								Previous
							</button>
							<button
								type="button"
								data-testid="file-preview-pdf-next"
								disabled={clamped >= preview.pageCount}
								onClick={() => setPage((p) => Math.min(preview.pageCount, p + 1))}
								className={SMALL_BTN}
							>
								Next
							</button>
						</div>
					)}
				</div>
				<div className="flex justify-center lh-well lh-notch p-3">
					<img
						key={src}
						src={src}
						alt={`${preview.name}, page ${clamped}`}
						style={{ aspectRatio: String(preview.aspect || 0.77) }}
						className="max-h-[68vh] w-auto max-w-full object-contain"
					/>
				</div>
			</div>
		);
	}

	if (preview.kind === "markdown") {
		return (
			<div data-testid="file-preview-markdown" className="flex flex-col gap-3">
				<div className="flex flex-wrap items-center justify-between gap-2">
					<Segmented label="Markdown preview mode" testid="file-preview-md-mode" options={MD_MODES} value={mdMode} disabled={false} onChange={setMdMode} />
					<CopyButton text={preview.text} data-testid="file-preview-copy-text" className={SMALL_BTN}>
						Copy text
					</CopyButton>
				</div>
				{mdMode === "rendered" ? (
					<div className="max-h-[65vh] overflow-y-auto lh-well lh-notch px-5 py-4">
						<MessageResponse>{preview.text}</MessageResponse>
					</div>
				) : (
					<pre className="max-h-[65vh] overflow-auto lh-well lh-notch p-4 font-mono text-sm leading-relaxed whitespace-pre-wrap break-words text-ink">
						{preview.text}
					</pre>
				)}
			</div>
		);
	}

	return (
		<div data-testid="file-preview-text" className="flex flex-col gap-3">
			<div className="flex justify-end">
				<CopyButton text={preview.text} data-testid="file-preview-copy-text" className={SMALL_BTN}>
					Copy text
				</CopyButton>
			</div>
			<pre className="max-h-[65vh] overflow-auto lh-well lh-notch p-4 font-mono text-sm leading-relaxed whitespace-pre-wrap break-words text-ink">
				{preview.text}
			</pre>
		</div>
	);
}
