/**
 * Keyboard shortcuts — the single document-level keydown listener. Owns the pieces that belong to no surface in particular:
 *
 * - Tab moves focus as usual; an open modal dialog keeps it inside
 *   (trapTabInDialog in focus-hygiene.ts).
 * - Esc is a layered dismiss: topmost popover first (popovers stopPropagation
 *   on their own Esc — useMenuDismiss), then abort of an
 *   in-flight turn.
 * - Global actions dispatch lh:kbd-<action> window events; surfaces that are
 *   mounted listen (the lh:chat-renamed pattern). A surface that isn't
 *   mounted simply doesn't listen — an F2 on the graph view is a no-op, not
 *   an error. Actions live in src/shared/core/keyboard.ts, the ONE table.
 *
 * Listeners attach at the WINDOW level (bubble's last stop) so every
 * component-level handler — popovers' own Esc, the composer's Esc — gets the
 * event first and can claim it with stopPropagation.
 */

import { useCallback, useEffect, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { useNavigate } from "react-router";
import { actionForBinding, bindingForAction, bindingKeys, eventBinding, isTypingSurface, kbdEventForAction, KEYBOARD_ACTIONS, KEY_SCOPES, type KeyAction } from "@/shared/core";
import { showFocusRingAfterTab, trapTabInDialog } from "@/frontend/components/focus-hygiene";
import { usePresence } from "@/frontend/components/presence";
import { useSpaces } from "@/frontend/components/space-context";
import { ASK_PAGE, ASK_RESUME_STATE, isAskPage } from "@/frontend/components/teacher/ask-place";
import { followMoves } from "@/frontend/components/teacher/follow";
import { DialogSheet } from "@/frontend/components/ui/dialog-sheet";
import { KEYCAP } from "@/frontend/components/ui/key-hint";

export function KeyboardShortcuts() {
	const navigate = useNavigate();
	const [shortcutsOpen, setShortcutsOpen] = useState(false);
	const presence = usePresence(shortcutsOpen);

	// Navigate inside a ref so the keydown listener (attached once) never
	// goes stale.
	const navigateRef = useRef(navigate);
	navigateRef.current = navigate;
	const spaces = useSpaces();
	const spacesRef = useRef(spaces);
	spacesRef.current = spaces;

	// Global commands we own run here; surface commands ride the window
	// event for the mounted surface to catch.
	const run = useCallback((action: KeyAction) => {
		switch (action) {
			case "new-session":
				navigateRef.current("/new");
				break;
			case "open-settings":
				navigateRef.current("/settings");
				break;
			case "jump-graph":
				navigateRef.current("/graph");
				break;
			default:
				// The mounted surface owns Find (session text / graph nodes) and the rest.
				window.dispatchEvent(new CustomEvent(kbdEventForAction(action)));
		}
	}, []);

	// The top bar's Menu opens the list through the same event as the other surfaces' actions.
	useEffect(() => {
		const name = kbdEventForAction("shortcuts");
		const onOpen = () => setShortcutsOpen(true);
		window.addEventListener(name, onOpen);
		return () => window.removeEventListener(name, onOpen);
	}, []);

	useEffect(() => {
		const onKeyDown = (e: KeyboardEvent) => {
			if (e.key === "Escape") {
				// THE ONE-ESC LAW: one Esc, one action, on the topmost active
				// layer. Field-level handlers claim at their element (focus in
				// a field: the field's action); every SURFACED layer (popovers,
				// plan, overlays, dialogs) claims at the DOCUMENT level, which
				// fires before this window listener — so reaching here means
				// NOTHING is surfaced and no field is focused. The fallback
				// aborts the turn (a server-side turn has no client request
				// to abort — the abort seam in Chat decides what's honestly
				// stoppable, layered by escAbortTarget).
				window.dispatchEvent(new CustomEvent("lh:kbd-abort-turn"));
				return;
			}

			// ── Registry dispatch.
			const action = actionForBinding(eventBinding(e));
			if (!action) return;

			// The input guard: inside a typing surface only mod/alt combos
			// fire (they never type a character). Bare keys — "?" included —
			// pass through so the field keeps them.
			if (isTypingSurface(e) && !(e.metaKey || e.ctrlKey || e.altKey)) return;

			// Claim Mod+F (browser finder) and Mod+B (file tree) so defaults don't fire too.
			if (action === "find" || action === "toggle-file-tree") e.preventDefault();
			run(action);
		};
		window.addEventListener("keydown", onKeyDown);
		return () => window.removeEventListener("keydown", onKeyDown);
	}, [run]);

	// The desktop app's own menu opens Settings on a section.
	useEffect(() => window.lh?.onOpenSettings?.((section) => navigateRef.current(`/settings?section=${encodeURIComponent(section)}`)), []);

	// The Mac menu's File and Go items. Their keys never reach the page, so
	// each runs once, from here. A page the agent opened in a window made
	// again comes the same way, with its space.
	useEffect(
		() =>
			window.lh?.onMenu?.((item) => {
				if (item === "back") navigateRef.current(-1);
				else if (item === "forward") navigateRef.current(1);
				else if (item.startsWith("go:")) {
					const [page = "/", query] = item.slice(3).split("?");
					const space = new URLSearchParams(query).get("space");
					const { active, setActive } = spacesRef.current;
					// With a space, the same switch Follow makes for a change's space.
					const moves = followMoves({ page, spaceId: space === "none" ? null : (space ?? active) }, { path: location.pathname, activeSpace: active, lessonDraft: false, asked: true });
					if (moves.switchSpace) setActive(moves.switchSpace.to);
					const resume = page === ASK_PAGE && !isAskPage(location.pathname);
					navigateRef.current(page, resume ? { state: ASK_RESUME_STATE } : undefined);
				} else run(item as KeyAction);
			}),
		[run],
	);

	useEffect(() => {
		document.addEventListener("keydown", trapTabInDialog, true);
		const stopRing = showFocusRingAfterTab(document);
		return () => {
			document.removeEventListener("keydown", trapTabInDialog, true);
			stopRing();
		};
	}, []);

	if (!presence.mounted) return null;
	return createPortal(
		<DialogSheet title="Keyboard shortcuts" state={presence.state} testid="shortcuts" onClose={() => setShortcutsOpen(false)} wide>
			<ShortcutList />
		</DialogSheet>,
		document.body,
	);
}

/** Every shortcut with its keys, one column per place it works in. */
function ShortcutList() {
	return (
		<div className="grid gap-x-10 gap-y-6 sm:grid-cols-2">
			{KEY_SCOPES.map(({ scope, label }) => (
				<div key={scope} className="flex flex-col gap-0.5">
					<h3 className="lh-inner-title">{label}</h3>
					{KEYBOARD_ACTIONS.filter((a) => a.scope === scope).map((a) => (
						<div key={a.id} className="flex items-center justify-between gap-4 py-1.5 text-ui text-ink">
							{a.label}
							<span className="flex shrink-0 gap-1.5">
								{bindingKeys(bindingForAction(a.id)).map((key, i) => (
									<kbd key={i} className={KEYCAP}>
										{key}
									</kbd>
								))}
							</span>
						</div>
					))}
				</div>
			))}
		</div>
	);
}
