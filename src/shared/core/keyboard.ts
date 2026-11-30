/**
 * Keyboard shortcuts — the single source of truth for every app action that
 * has a binding. This module is PURE (no React, no window access at module
 * scope beyond the guarded helpers) so it can render the shortcuts list and match
 * events without touching any component.
 *
 * Design:
 * - Tab is not bound: it moves focus as usual (the lesson's text fields and
 *   modal dialogs handle it themselves, see keyboard-shortcuts.tsx).
 * - Esc is a layered dismiss: topmost popover (each popover stopPropagation's
 *   its own Esc) → abort in-flight turn.
 * - The keys are fixed. Changed keys an older version saved in
 *   localStorage (`lh:keymap`) are no longer read.
 *
 * Binding strings are normalized, cross-platform:
 *   "mod+d"    — mod = ⌘ on macOS, Ctrl elsewhere (both are accepted live)
 *   "shift+tab", "alt+arrowdown", "mod+shift+f", "?", "f2", "escape"
 * Order is fixed: mod, alt, shift, then the key.
 */

export type KeyAction =
	| "sessions-search"
	| "jump-graph"
	| "new-session"
	| "rename-session"
	| "shortcuts"
	| "find"
	| "question-focus"
	| "question-next-row"
	| "question-prev-row"
	| "question-pick-row"
	| "question-submit"
	| "question-pick-number"
	| "calculator-keep"
	| "page-magnify"
	| "open-settings"
	| "toggle-user-thinking"
	| "toggle-file-tree";

/** Where the shortcuts list groups an action (display only — dispatch is
 *  global; a seam that isn't mounted simply no-ops). */
type KeyScope = "global" | "chat";

/** Each scope's heading, in display order (the shortcuts list). */
export const KEY_SCOPES: readonly { scope: KeyScope; label: string }[] = [
	{ scope: "global", label: "Everywhere" },
	{ scope: "chat", label: "In a lesson" },
];

interface KeyActionDef {
	id: KeyAction;
	/** The label in the shortcuts list. */
	label: string;
	scope: KeyScope;
	binding: string;
	/** Display-only (shortcuts list) — contextual keys a SURFACE owns (the
	 *  question dock's row machine), or a gesture; never dispatched from the
	 *  registry, so they can't leak to pages where the surface isn't mounted. */
	displayOnly?: boolean;
}

export const KEYBOARD_ACTIONS: readonly KeyActionDef[] = [
	{ id: "open-settings", label: "Open Settings", scope: "global", binding: "mod+," },
	{ id: "sessions-search", label: "Search lessons", scope: "global", binding: "mod+shift+f" },
	{ id: "jump-graph", label: "Go to Graph", scope: "global", binding: "mod+g" },
	{ id: "new-session", label: "Study", scope: "global", binding: "mod+n" },
	{ id: "toggle-file-tree", label: "Show or hide File Tree", scope: "global", binding: "mod+b" },
	{ id: "rename-session", label: "Rename lesson", scope: "chat", binding: "f2" },
	{ id: "toggle-user-thinking", label: "Show or hide all your thinking", scope: "chat", binding: "mod+t" },
	// Mod+F is surface-scoped: the Files and Graph pages' Find and a lesson's
	// text Find share one action/binding. Only the page on screen listens.
	{ id: "find", label: "Find", scope: "global", binding: "mod+f" },
	{ id: "shortcuts", label: "Show keyboard shortcuts", scope: "global", binding: "?" },
	// The question dock's row machine — displayOnly: the dock owns
	// the keys while a question is expanded; the registry never dispatches
	// them, so bare arrows stay free everywhere else.
	{ id: "question-focus", label: "Move between your thinking and the answers", scope: "chat", binding: "tab", displayOnly: true },
	{ id: "question-next-row", label: "Next answer", scope: "chat", binding: "arrowdown", displayOnly: true },
	{ id: "question-prev-row", label: "Previous answer", scope: "chat", binding: "arrowup", displayOnly: true },
	{ id: "question-pick-row", label: "Pick answer", scope: "chat", binding: "space", displayOnly: true },
	{ id: "question-submit", label: "Submit answer", scope: "chat", binding: "enter", displayOnly: true },
	// Number keys are drawn as one keycap, "1-9".
	{ id: "question-pick-number", label: "Pick an answer by its number", scope: "chat", binding: "1-9", displayOnly: true },
	// The writing box's calculator (math-box-calculator.ts): the sum ends with "=", Tab keeps the answer.
	{ id: "calculator-keep", label: "Keep the calculator's answer, shown after a sum ending in =", scope: "chat", binding: "tab", displayOnly: true },
	// The page magnifier (crates/shell/src/shim.js): a pinch has no key, so its label says it.
	{ id: "page-magnify", label: "Magnify the page, or pinch", scope: "global", binding: "mod+scroll", displayOnly: true },
];

/** The key map: each dispatched binding to its action. */
const KEYMAP: ReadonlyMap<string, KeyAction> = new Map(KEYBOARD_ACTIONS.filter((def) => !def.displayOnly).map((def) => [def.binding, def.id]));

/** Which action a normalized binding fires, if any. */
export function actionForBinding(binding: string): KeyAction | undefined {
	return KEYMAP.get(binding);
}

/** One action's binding, for display. */
export function bindingForAction(id: KeyAction): string {
	return KEYBOARD_ACTIONS.find((a) => a.id === id)?.binding ?? "";
}

/**
 * Normalize a KeyboardEvent to a canonical binding string. Rules:
 * - mod matches BOTH meta (⌘) and ctrl — Ctrl+K works on a Mac keyboard too.
 * - a printable key ("?") bakes its shift in: "shift+/?" collapses to "?".
 * - with mod or alt held, a single non-ASCII character falls back to its physical A-Z or comma
 *   position (Russian Ctrl+"л" is mod+k). ASCII characters follow `key`, so AZERTY and Dvorak
 *   keep working.
 */
export function eventBinding(e: KeyboardEvent): string {
	const mod = e.metaKey || e.ctrlKey;
	// A bare printable key bakes its shift into the character ("?" not
	// "shift+/"), so it returns alone. With a real modifier riding along,
	// shift is explicit (⌘⇧F = "mod+shift+f"); non-printable keys (Tab,
	// arrows) always keep their shift (Shift+Tab = "shift+tab").
	if (e.key.length === 1 && !mod && !e.altKey) return e.key.toLowerCase();
	const mods: string[] = [];
	if (mod) mods.push("mod");
	if (e.altKey) mods.push("alt");
	if (e.shiftKey) mods.push("shift");
	return [...mods, modifiedKey(e)].join("+");
}

/** The key part of a modified binding. A non-ASCII `key` (the layout's own letter) falls back
 *  to `code` (KeyK is "k", Comma is ","), the only keys the shortcuts bind by character. */
function modifiedKey(e: KeyboardEvent): string {
	const key = e.key.toLowerCase();
	// Look at the reported character: lowercasing can make it longer.
	if (e.key.length !== 1 || e.key <= "\x7f" || !(e.metaKey || e.ctrlKey || e.altKey)) return key;
	if (e.code === "Comma") return ",";
	const letter = /^Key([A-Z])$/.exec(e.code);
	return letter?.[1] ? letter[1].toLowerCase() : key;
}

/** The window event name a registry action dispatches/answers on —
 *  the ONE spelling shared by the dispatcher (keyboard-shortcuts) and
 *  every surface listener, so a name mismatch (a shortcut that silently
 *  does nothing) is structurally impossible.
 */
export function kbdEventForAction(action: KeyAction): string {
	return `lh:kbd-${action}`;
}

/** True when the event lands in a typing surface (input, textarea, or a
 *  contentEditable). In one, only mod/alt combos (and Tab, which types
 *  nothing) may fire — bare keys belong to the field (typing, caret). */
export function isTypingSurface(e: KeyboardEvent): boolean {
	const target = e.target as HTMLElement | null;
	if (!target) return false;
	const tag = target.tagName;
	if (tag === "INPUT" || tag === "TEXTAREA" || tag === "SELECT") return true;
	return target.isContentEditable;
}

/** True while an input method (Chinese, Japanese, Korean) is composing text,
 *  including WebKit's confirmation Enter (isComposing false, keyCode 229). */
export function isImeComposing(e: {
	key?: string;
	isComposing?: boolean;
	keyCode?: number;
	nativeEvent?: { isComposing?: boolean; keyCode?: number };
}): boolean {
	return Boolean(e.isComposing || e.nativeEvent?.isComposing || e.keyCode === 229 || e.nativeEvent?.keyCode === 229 || e.key === "Process");
}

/** macOS styling for binding display ("⌘D", "⇧⇥", "⌥↑"). */
export const IS_MAC =
	typeof navigator !== "undefined" && /mac/i.test(navigator.platform || navigator.userAgent);

const KEY_GLYPH: Record<string, string> = {
	arrowup: "↑",
	arrowdown: "↓",
	arrowleft: "←",
	arrowright: "→",
	enter: "↵",
	tab: "⇥",
	escape: "Esc",
	space: "Space",
	scroll: "Scroll",
};

/** A binding as its modifiers and its key ("mod+shift++" → ["mod", "shift"], "+"). */
function splitBinding(binding: string): { mods: string[]; key: string } {
	// The key itself can be "+", so it is read before splitting.
	if (binding === "+") return { mods: [], key: "+" };
	if (binding.endsWith("++")) return { mods: binding.slice(0, -2).split("+"), key: "+" };
	const parts = binding.split("+");
	const key = parts.pop()!; // last part is always the key
	return { mods: parts, key: key === " " ? "space" : key };
}

const KEY_NAME: Record<string, string> = { mod: IS_MAC ? "⌘" : "Ctrl", alt: IS_MAC ? "⌥" : "Alt", shift: "Shift", enter: IS_MAC ? "Return" : "Enter", tab: "Tab" };

/** A binding as one name per key, for a row of keycaps: "mod+shift+f" → ["⌘", "Shift", "F"]. */
export function bindingKeys(binding: string): string[] {
	const { mods, key } = splitBinding(binding);
	return [...mods, key].map((k) => KEY_NAME[k] ?? KEY_GLYPH[k] ?? k.toUpperCase());
}

const MAC_MOD_GLYPH: Record<string, string> = { mod: "⌘", alt: "⌥", shift: "⇧" };
const PLAIN_MOD_NAME: Record<string, string> = { mod: "Ctrl", alt: "Alt", shift: "Shift" };

/** A binding as the short text inside a button: "⌘⇧F" on a Mac, "Ctrl+Shift+F" elsewhere. */
export function keyHintText(binding: string, mac: boolean): string {
	const { mods, key } = splitBinding(binding);
	const keyName = KEY_GLYPH[key] ?? key.toUpperCase();
	if (mac) return [...mods.map((m) => MAC_MOD_GLYPH[m]), keyName].join("");
	return [...mods.map((m) => PLAIN_MOD_NAME[m]), keyName].join("+");
}

const ARIA_MOD_NAME: Record<string, (mac: boolean) => string> = { mod: (mac) => (mac ? "Meta" : "Control"), alt: () => "Alt", shift: () => "Shift" };

/** A binding in the form of the `aria-keyshortcuts` attribute: "Meta+Shift+F", "Control+,", "F2". */
export function ariaKeyShortcuts(binding: string, mac: boolean): string {
	const { mods, key } = splitBinding(binding);
	return [...mods.map((m) => ARIA_MOD_NAME[m]!(mac)), key.length === 1 ? key.toUpperCase() : key[0]!.toUpperCase() + key.slice(1)].join("+");
}
