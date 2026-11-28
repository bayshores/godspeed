import { Link } from "react-router";
import { ErrorLine } from "@/frontend/components/error-line";
import { useGuardedAction } from "@/frontend/components/use-guarded-action";
import { jsonInit, send } from "@/frontend/lib/api";
import { cn } from "@/frontend/lib/utils";
import { ACTIVITY_ROW, ACTIVITY_ROWS } from "./activity-look";
import { askHref } from "./ask-place";
import type { AskedRow } from "./asked-model";
import { RoundRows, useStepCite } from "./round-rows";
import type { Asked } from "./teacher-context";

const STEP = "flex min-h-7 w-full items-center gap-2.5 py-1 text-left";

/**
 * "You asked", first in the teacher's Activity: one row per chat of the Ask
 * page the teacher works in, waits in or has just answered, named by its
 * first line. While it works the row lists its steps as they come, the newest
 * with the writing pencil, and has Stop. Once it has answered the row says
 * so, and Read opens the chat on the Ask page. A chat whose teacher waits for
 * the learner says so, and Answer opens it. A line that could not be sent
 * says so, with Try again.
 */
export function AskedRows({ name, asked }: { name: string; asked: Asked }) {
	const cite = useStepCite();
	if (asked.rows.length === 0 && asked.unsent.length === 0) return null;
	return (
		<section data-testid="activity-asked" className="flex flex-col gap-3">
			<h3 className="lh-inner-title">You asked</h3>
			<div className={ACTIVITY_ROWS}>
				{asked.unsent.map((line) => (
					<div key={line} data-testid="asked-unsent" className={cn(ACTIVITY_ROW, "lh-rise flex items-center gap-3 py-2.5")}>
						<span className="flex min-w-0 flex-1 flex-col gap-0.5">
							<span className="truncate text-item text-ink" title={line}>
								{line}
							</span>
							<span role="alert" className="text-ui text-ans-wrong">
								It didn't go through.
							</span>
						</span>
						<button type="button" data-testid="asked-retry" onClick={() => asked.retry(line)} className="lh-btn lh-btn-small lh-btn-main shrink-0">
							Try again
						</button>
					</div>
				))}
				{asked.rows.map((row) => (
					<Row key={row.id} row={row} name={name} asked={asked} onLink={cite.open} />
				))}
			</div>
			{cite.dialog}
		</section>
	);
}

const SAYS: Record<Exclude<AskedRow["state"], "working">, (name: string) => string> = {
	"needs you": (name) => `${name} needs you`,
	replied: (name) => `${name} replied`,
};

function Row({ row, name, asked, onLink }: { row: AskedRow; name: string; asked: Asked; onLink: Parameters<typeof RoundRows>[0]["onLink"] }) {
	const { busy, error, run } = useGuardedAction();
	const stop = () =>
		void run(async () => {
			const { error, status } = await send("/api/activity/abort", jsonInit("POST", { kind: "turn", id: row.id }));
			// Not found / not running: it already ended, which is what Stop wants.
			return status === 404 || status === 409 ? null : error;
		});
	const steps = row.state === "working" && asked.round?.chatId === row.id ? asked.round.rows : [];
	return (
		<div data-testid="asked-row" data-state={row.state} className={cn(ACTIVITY_ROW, "lh-rise flex flex-col")}>
			<div className="flex items-center gap-3 py-2.5">
				<span className="flex min-w-0 flex-1 flex-col gap-0.5">
					<span className="truncate text-item text-ink" title={row.title}>
						{row.title}
					</span>
					{/* Keyed by the state, as the link is, so both step in again when it changes. */}
					{row.state !== "working" && (
						<span key={row.state} data-testid="asked-says" className="lh-block-in truncate text-ui text-ink-2">
							{SAYS[row.state](name)}
						</span>
					)}
				</span>
				{row.state === "working" ? (
					<button type="button" data-testid="asked-stop" onClick={stop} disabled={busy} aria-label={`Stop the reply to ${row.title}`} className="lh-btn lh-btn-small shrink-0">
						Stop
					</button>
				) : (
					<Link key={row.state} to={askHref(row.id)} data-testid="asked-open" className={cn("lh-btn lh-btn-small lh-block-in shrink-0", row.state === "needs you" && "lh-btn-main")}>
						{row.state === "needs you" ? "Answer" : "Read"}
					</Link>
				)}
			</div>
			{steps.length > 0 && (
				<ol data-testid="asked-steps" className="flex flex-col pb-2.5">
					<RoundRows rows={steps} writing testid="asked-step" rowClass={STEP} onLink={onLink} />
				</ol>
			)}
			<ErrorLine error={error && "Stop didn't go through. Try again."} className="pb-2.5 text-ui text-ans-wrong" />
		</div>
	);
}
