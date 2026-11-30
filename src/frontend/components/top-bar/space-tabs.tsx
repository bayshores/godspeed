import { useRef, useState } from "react";
import { Link, useLocation } from "react-router";
import { useLitMarker } from "@/frontend/components/lit-marker";
import { useSpaces } from "@/frontend/components/space-context";
import { spaceColorVar, useSpaceInk } from "@/frontend/components/space-color";
import { SpaceDialog, type SpaceDialogMode } from "@/frontend/components/space-dialog";
import { STRIP, useTabStrip } from "@/frontend/components/tab-strip";
import { ASK_PAGE, ASK_RESUME_STATE } from "@/frontend/components/teacher/ask-place";
import { chip } from "@/frontend/components/ui/chip";
import { tabWorkTag } from "@/frontend/components/work/work-model";
import { cn } from "@/frontend/lib/utils";
import { BAR_TAB, barTabState } from "./bar-look";
import { useBarHosts } from "./bar-slots";
import { ClosedSpacesMenu } from "./closed-spaces-menu";

/** Squeezed, a tab still shows about this many letters of its name (the
 *  last room goes to the ellipsis); past that the tabs scroll. */
const TAB_NAME_LETTERS = 8;

// The dialog compares its mode by identity: one object for every open.
const CREATE = { kind: "create" } as const;

/**
 * Home, Ask (the page where the learner talks to the teacher), then one tab
 * per open space, then the + (add a space, reopen a closed one, the lessons
 * with no space). A space's tab switches the window to it and opens its
 * Progress page. It carries a tag while the
 * teacher still has files of it to read. The lit tab, or the lit +, is
 * followed by the page's crumb (bar-slots.tsx) on the same block: one
 * block that slides to whatever is lit ([data-lit]). The lit space names
 * its second ink for the page (useSpaceInk).
 */
export function SpaceTabs({ selected }: { selected: string }) {
	const { spaces, setActive } = useSpaces();
	const [dialog, setDialog] = useState<SpaceDialogMode | null>(null);
	const openSpaces = spaces.filter((s) => !s.closed);
	const litSpace = openSpaces.find((s) => s.id === selected);
	useSpaceInk(litSpace?.color ?? null);
	const strip = useTabStrip("[data-lit]", `${selected} ${openSpaces.length}`);
	const navRef = useRef<HTMLElement>(null);
	// After the strip has brought the lit tab into sight. A page change slides it too, as the crumb comes or goes.
	const { pathname } = useLocation();
	const paper = useLitMarker(navRef, "[data-lit]", `${selected} ${pathname}`);
	const { crumbRef } = useBarHosts();
	const crumb = <span ref={crumbRef} data-testid="bar-crumb" className="flex shrink-[9999] items-center gap-4 pr-4 text-ui font-medium whitespace-nowrap text-ink empty:hidden" />;
	return (
		// Starts squeezed (every unlit name at its few letters) and grows to full
		// names with the room the bar's chips leave; below squeezed, the tabs scroll.
		<nav ref={navRef} aria-label="Spaces" data-testid="space-tabs" className="relative isolate mr-auto flex max-w-max min-w-0 grow basis-[min-content] items-stretch">
			{/* Under a space's tab the block is the space's color, an index tab; under Home, Ask and the + it is the page's paper. */}
			<div ref={paper} hidden aria-hidden className={cn("lh-lit-marker", !litSpace && "bg-background")} style={litSpace && { background: spaceColorVar(litSpace.color) }} />
			<Link to="/" data-testid="nav-home" aria-current={selected === "today" ? "page" : undefined} data-lit={selected === "today" ? "" : undefined} className={cn(BAR_TAB, "shrink-0", barTabState(selected === "today"))}>
				Home
			</Link>
			<Link to={ASK_PAGE} state={selected === "ask" ? undefined : ASK_RESUME_STATE} data-testid="nav-ask" aria-current={selected === "ask" ? "page" : undefined} data-lit={selected === "ask" ? "" : undefined} className={cn(BAR_TAB, "shrink-0", barTabState(selected === "ask"))}>
				Ask
			</Link>
			{/* Too many tabs to fit even squeezed: they scroll, fading out at a cut edge; Home, Ask and the + stay put. */}
			<div
				{...strip}
				data-testid="space-tabs-strip"
				className={cn("lh-tab-strip flex shrink-[9999] items-stretch", STRIP)}
			>
				{openSpaces.map((c) => {
					const tag = tabWorkTag(c);
					const lit = selected === c.id;
					// One wrapper either way, so lighting a tab never remounts its link (and its focus).
					return (
						<div key={c.id} data-lit={lit ? "" : undefined} className={lit ? "flex max-w-full shrink-0 items-stretch" : "contents"}>
							<Link
								to="/space"
								data-testid={`space-option-${c.id}`}
								data-teacher-target={`space:${c.id}`}
								aria-current={lit ? "page" : undefined}
								onClick={() => setActive(c.id)}
								className={cn(
									BAR_TAB,
									// An unlit tab's name gives way first, down to a few letters; the dot and the tag keep their
									// room. The lit tab and the page's crumb after it never give way to the other tabs.
									"min-w-auto grid",
									// Its wrapper is never wider than the strip, and while the strip cuts tabs off, the strip less the
									// fades' overhang past its padding (2 × (24 − 16) px): centered, its dot and name are clear of both
									// fades and a long name ends in "…". In a strip that narrow the crumb's name gives way first,
									// then the tab's name, down to the dot.
									lit ? "grid-cols-[auto_fit-content(240px)_auto]" : "grid-cols-[auto_minmax(auto,max-content)_auto]",
									barTabState(lit),
								)}
							>
								{/* On its own color the square is in the ink the name is in. */}
								<span aria-hidden className="size-2.5 shrink-0" style={{ background: lit ? "currentColor" : spaceColorVar(c.color) }} />
								{/* Capped: a tab shrinks by its full width, so one long name
								    would squeeze the others to a letter. */}
								<span title={c.name} style={lit ? undefined : { minWidth: c.name.length > TAB_NAME_LETTERS ? `${TAB_NAME_LETTERS}ch` : "max-content" }} className="max-w-[240px] truncate">
									{c.name}
								</span>
								{tag && (
									// On the lit tab's color the tag is the block's ink with the color for its words, and waits for the block as the name does.
									<span data-testid={`space-work-${c.id}`} title="Files the teacher still has to read" className={cn(chip("lit", "tag"), lit && "bg-on-space motion-safe:delay-(--lh-dur-fast)")} style={lit ? { color: spaceColorVar(c.color) } : undefined}>
										{tag}
									</span>
								)}
							</Link>
							{lit && crumb}
						</div>
					);
				})}
			</div>
			{/* Outside the strip, the + and its crumb never scroll away; the crumb gives way after the tabs. */}
			<div data-lit={selected === "plus" ? "" : undefined} className={selected === "plus" ? "flex items-stretch" : "contents"}>
				<ClosedSpacesMenu lit={selected === "plus"} onAdd={() => setDialog(CREATE)} />
				{selected === "plus" && crumb}
			</div>
			<SpaceDialog mode={dialog} onClose={() => setDialog(null)} />
		</nav>
	);
}
