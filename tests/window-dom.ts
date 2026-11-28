/** A linkedom page for the teacher's panel and the setup card. Import this before any component. */
import { parseHTML } from "linkedom";

export const dom = parseHTML("<!doctype html><html><body></body></html>");
const frame = (cb: () => void) => setTimeout(cb, 0);
Object.assign(dom.document, { hasFocus: () => true });
// linkedom lays nothing out: a box has no room until a test gives it some.
for (const side of ["clientWidth", "clientHeight"]) Object.defineProperty(dom.window.HTMLElement.prototype, side, { get: () => 0, configurable: true });
Object.assign(dom.window, {
	matchMedia: () => ({ matches: false, addListener() {}, removeListener() {}, addEventListener() {}, removeEventListener() {} }),
	requestAnimationFrame: frame,
	cancelAnimationFrame: clearTimeout,
});
Object.assign(globalThis, {
	window: dom.window,
	document: dom.document,
	Element: dom.window.Element,
	HTMLElement: dom.window.HTMLElement,
	IS_REACT_ACT_ENVIRONMENT: true,
	requestAnimationFrame: frame,
	cancelAnimationFrame: clearTimeout,
	ResizeObserver: class {
		observe() {}
		disconnect() {}
	},
	getComputedStyle: () => ({ getPropertyValue: (name: string) => (name === "--lh-bar" ? "#24231f" : name.startsWith("--lh") || name === "--border" ? "#d7d5cb" : "") }),
	fetch: () => Promise.resolve({ ok: true, json: () => Promise.resolve({ folder: "/home/ada/godspeed", short: "~/godspeed" }) }),
});
