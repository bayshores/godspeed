import { useState } from "react";
import { useFold } from "@/frontend/components/use-fold";
import { cn } from "@/frontend/lib/utils";
import { IDEA_GROUPS, IDEA_KEY, IdeaGroups } from "./idea-list";
import type { IdeaGroup } from "./starter-model";

/** "Try asking" under a new chat's field: its name, then the page's lines as chips as wide as their
 *  words, each sent as if typed, then "All ideas", which unfolds every group under them. `off` while
 *  nothing can answer them (the agent can't run): dim, and no key takes a click. */
export function TryAsking({ starters, groups, off, onSend }: { starters: readonly string[]; groups: readonly IdeaGroup[]; off: boolean; onSend: (line: string) => void }) {
	const [all, setAll] = useState(false);
	const fold = useFold(all);
	if (starters.length === 0) return null;
	return (
		<div data-testid="talk-try" inert={off} className={cn("flex flex-wrap items-center gap-2 transition-opacity duration-(--lh-dur) ease-(--lh-ease-out)", off && "opacity-45")}>
			<h2 className="lh-inner-title pr-2 text-ink-2">Try asking</h2>
			{starters.map((line) => (
				<button key={line} type="button" data-testid="talk-starter" onClick={() => onSend(line)} className={cn(IDEA_KEY, "w-auto")}>
					{line}
				</button>
			))}
			{!all && (
				<button type="button" data-testid="talk-all-ideas" onClick={() => setAll(true)} className="lh-btn">
					All ideas
				</button>
			)}
			{fold.mounted && (
				<div className="lh-collapse basis-full" data-state={fold.state}>
					<div>
						<div className={cn(IDEA_GROUPS, "pt-2")}>
							<IdeaGroups groups={groups} onSend={onSend} />
						</div>
					</div>
				</div>
			)}
		</div>
	);
}
