import type { ComponentPropsWithoutRef, CSSProperties, ReactNode } from "react";
import { BARS } from "@/frontend/components/top-bar/bar-look";
import { cn } from "@/frontend/lib/utils";

/** Where the top bar ends, the line a BarWindow hangs from: one line or two (`--lh-bar-h`), 0 with no bar. */
export function barBottom(): number {
	let bottom = 0;
	for (const bar of document.querySelectorAll(BARS)) bottom = Math.max(bottom, bar.getBoundingClientRect().bottom);
	return bottom;
}

/** Has `observer` see the top bar and the page's words in it change size: a page's words come,
 *  go and change with no window resize. */
export function observeBar(observer: ResizeObserver): void {
	// The bar's second line, in a narrow window, is padding: only the border box grows.
	for (const bar of document.querySelectorAll(BARS)) observer.observe(bar, { box: "border-box" });
}

/**
 * A window hanging from the top bar over the page: the Teacher's, a lesson plugin's page, and the
 * left-docked File Tree drawer. It is made of the bar and grows down out of it (.lh-hang), either
 * `right` px from the window's right edge or `left` px from the left edge. Flush with that edge its
 * bottom corner is square; with no height it is docked, running to the window's bottom, meeting the
 * bar square and sliding out sideways (.lh-dock on the right, .lh-dock-left on the left). All
 * BarWindows portal to the body on open, so the one opened last lies over the other.
 */
export function BarWindow({
	right,
	left,
	width,
	height,
	state,
	className,
	children,
	...section
}: {
	right?: number;
	left?: number;
	width: number;
	height: number | null;
	/** "closed" while it goes back where it came from. */
	state: "open" | "closed";
	className?: string;
	children: ReactNode;
} & Omit<ComponentPropsWithoutRef<"section">, "style" | "className" | "children">) {
	const docked = height === null;
	const onLeft = left !== undefined;
	const edgeStyle: CSSProperties = onLeft ? { left } : { right: right ?? 0 };
	const cornerStyle: CSSProperties = onLeft
		? left === 0
			? { "--lh-bl": "0px" } as CSSProperties
			: {}
		: right === 0
			? { "--lh-br": "0px" } as CSSProperties
			: {};
	return (
		<div
			data-state={state}
			style={{ ...edgeStyle, ...(docked && { "--lh-hang-step": "0px" }) } as CSSProperties}
			className={cn("lh-hang fixed top-(--lh-bar-h) z-(--lh-z-panel)", docked && (onLeft ? "lh-dock-left bottom-0" : "lh-dock bottom-0"))}
		>
			<section
				{...section}
				data-state={state}
				style={{ width, height: height ?? "100%", ...cornerStyle } as CSSProperties}
				className={cn("lh-popup lh-hang-body relative flex max-h-[calc(100dvh-var(--lh-bar-h))] max-w-[100vw] flex-col overflow-hidden font-ui", className)}
			>
				{children}
			</section>
		</div>
	);
}
