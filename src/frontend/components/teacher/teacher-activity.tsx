import type { AgentAction, GraphCostSummary } from "@/shared/core";
import { DEFAULT_TEACHER_NAME } from "@/shared/core";
import { useActivity, type ActivityFeed } from "@/frontend/components/activity-dock";
import { useGraphCosts } from "@/frontend/components/graph/use-graph-costs";
import { useProposals } from "@/frontend/components/proposals/proposals-context";
import { WaitingProposals } from "@/frontend/components/proposals/waiting-proposals";
import { useSpaces } from "@/frontend/components/space-context";
import { useNow } from "@/frontend/components/use-now";
import { cn } from "@/frontend/lib/utils";
import { useTeacher, type Asked } from "./teacher-context";
import { AskedRows } from "./asked-rows";
import { BackgroundJobs } from "./background-jobs";
import { safePage } from "./follow";
import { GraphCosts } from "./graph-costs";
import { pastLabel } from "./tour";
import { ACTIVITY_ROW, ACTIVITY_ROWS } from "./activity-look";
import { agoLabel, recentRows } from "./activity-model";

/**
 * The teacher's Activity, the whole of its panel: what the learner asked it
 * on the Ask page or with a page's key (asked-rows.tsx), the jobs running in
 * the background, its recent changes and what the open space's graph took. A
 * log to read and act on, never a place to type. What it is doing now sits
 * in the panel's head, and Follow beside it. It scrolls inside its parent,
 * which pads it.
 */

const NONE_ASKED: Asked = { rows: [], round: null, unsent: [], retry: () => {} };

export function TeacherActivity() {
	const teacher = useTeacher();
	const { feed } = useActivity();
	const name = teacher?.name ?? DEFAULT_TEACHER_NAME;
	const { active, spaces } = useSpaces();
	const costs = useGraphCosts(active);
	return (
		<ActivityList
			name={name}
			graph={costs && costs.runs.length > 0 ? { costs, space: spaces.find((s) => s.id === active)?.name ?? null } : null}
			recent={teacher?.recent ?? []}
			spaceNameOf={teacher?.spaceNameOf ?? (() => null)}
			onGo={teacher?.go}
			feed={feed}
			asked={teacher?.asked ?? NONE_ASKED}
		/>
	);
}

/** The list itself, from its data (exported for tests). */
export function ActivityList({
	name,
	recent,
	spaceNameOf,
	onGo,
	feed,
	asked,
	graph,
}: {
	name: string;
	recent: readonly AgentAction[];
	spaceNameOf: (id: string | null) => string | null;
	/** Jump to a Recent change's page and highlight its target. */
	onGo?: (action: AgentAction) => void;
	feed: ActivityFeed;
	/** What the learner asked the teacher that no page on screen shows. */
	asked: Asked;
	/** The open space's graph costs, once it has a run. */
	graph: { costs: GraphCostSummary; space: string | null } | null;
}) {
	const { count: proposalsCount } = useProposals();
	const now = useNow(recent.length > 0); // "2 min" stays true
	// A space's own row doesn't repeat its name.
	const rows = recentRows(recent.map((a) => ({ id: a.id, label: pastLabel(a.label), space: a.target?.kind === "space" ? null : spaceNameOf(a.spaceId), at: a.at, action: a })));
	const jobs = feed.jobs.length > 0 || feed.extractions.length > 0 || (feed.failed?.length ?? 0) > 0 || (feed.requests?.length ?? 0) > 0;
	const asks = asked.rows.length > 0 || asked.unsent.length > 0;

	return (
		<div data-testid="activity-list" className="flex min-h-0 flex-1 flex-col gap-7 overflow-y-auto">
			{recent.length === 0 && !jobs && !asks && !graph && proposalsCount === 0 && (
				<p data-testid="activity-empty" className="text-ui text-ink-2">
					Nothing yet. What {name} reads and builds shows here.
				</p>
			)}

			<WaitingProposals />

			<AskedRows name={name} asked={asked} />

			<BackgroundJobs feed={feed} />

			{rows.length > 0 && (
				<section className="flex flex-col gap-3">
					<h3 className="lh-inner-title">Recent</h3>
					<div data-testid="activity-recent" className={ACTIVITY_ROWS}>
						{rows.map((row) => {
							const action = row.action && safePage(row.action.page) ? row.action : null;
							const inside = (
								<>
									<span className="flex min-w-0 flex-1 items-baseline gap-2">
										<span className="truncate text-ink" title={row.label}>
											{row.label}
										</span>
										{row.times > 1 && <span className="shrink-0 text-ink-2">{row.times} times</span>}
										{row.space && <span className="shrink-0 text-ink-2">{row.space}</span>}
									</span>
									<span data-testid="activity-recent-time" className="shrink-0 font-count text-ink-2">
										{agoLabel(row.at, now)}
									</span>
								</>
							);
							return action && onGo ? (
								<button
									key={row.id}
									type="button"
									data-testid="activity-recent-row"
									onClick={() => onGo(action)}
									className={cn(ACTIVITY_ROW, "lh-press lh-row flex w-full items-baseline gap-3 py-2 text-left text-ui hover:bg-tone")}
								>
									{inside}
								</button>
							) : (
								<div key={row.id} data-testid="activity-recent-row" className={cn(ACTIVITY_ROW, "flex w-full items-baseline gap-3 py-2 text-ui")}>
									{inside}
								</div>
							);
						})}
					</div>
				</section>
			)}

			{graph && <GraphCosts costs={graph.costs} space={graph.space} />}
		</div>
	);
}
