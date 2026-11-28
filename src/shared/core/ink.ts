/**
 * Text and edge colors that read well on any dark background. Each level
 * starts at its own lightness as a soft ink (half the background's hue,
 * half the warm of paper, in OKLCH so it looks even across colors), then
 * moves lighter until it meets its contrast minimum. A picked color is first made dark enough
 * (darkBackground); Paper, the one light background, has hand-picked text
 * (appearance-model.ts). Browser-safe, pure.
 */

type InkLevel = "max" | "text" | "body" | "muted" | "faint" | "edge";

/** Each level's contrast minimum (WCAG ratio) and the lightness it starts at
 *  (OKLCH). Text is kept well under white, which glares on a dark page. Every
 *  text level is at least 4.5 (small text); an edge (field borders, empty
 *  bars) needs 3. */
const LEVELS: Record<InkLevel, { min: number; l: number }> = {
	max: { min: 7, l: 0.92 },
	text: { min: 7, l: 0.82 },
	body: { min: 6, l: 0.76 },
	muted: { min: 4.5, l: 0.68 },
	faint: { min: 4.5, l: 0.62 },
	edge: { min: 3, l: 0.47 },
};

/** The most of the background's hue text takes (OKLCH chroma), and the warm
 *  of paper it is mixed with half and half. */
const TINT = 0.03;
const WARM = { c: 0.02, h: (85 * Math.PI) / 180 };

type Rgb = [number, number, number];

function channels(hex: string): Rgb {
	const h = hex.length === 4 ? hex.slice(1).split("").map((c) => c + c).join("") : hex.slice(1, 7);
	return [0, 2, 4].map((i) => parseInt(h.slice(i, i + 2), 16) / 255) as Rgb;
}

function toHex(rgb: Rgb): string {
	return `#${rgb.map((c) => Math.round(Math.min(1, Math.max(0, c)) * 255).toString(16).padStart(2, "0")).join("")}`;
}

/** Every channel moved by `delta` (in 0..255 steps), clamped. */
export function shiftHex(hex: string, delta: number): string {
	return toHex(channels(hex).map((c) => c + delta / 255) as Rgb);
}

const toLinear = (c: number) => (c <= 0.04045 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4);
const toGamma = (c: number) => (c <= 0.0031308 ? 12.92 * c : 1.055 * Math.max(0, c) ** (1 / 2.4) - 0.055);

interface Oklch {
	l: number;
	c: number;
	h: number;
}

function toOklch(hex: string): Oklch {
	const [r, g, b] = channels(hex).map(toLinear) as Rgb;
	const l = Math.cbrt(0.4122214708 * r + 0.5363325363 * g + 0.0514459929 * b);
	const m = Math.cbrt(0.2119034982 * r + 0.6806995451 * g + 0.1073969566 * b);
	const s = Math.cbrt(0.0883024619 * r + 0.2817188376 * g + 0.6299787005 * b);
	const a = 1.9779984951 * l - 2.428592205 * m + 0.4505937099 * s;
	const bb = 0.0259040371 * l + 0.7827717662 * m - 0.808675766 * s;
	return { l: 0.2104542553 * l + 0.793617785 * m - 0.0040720468 * s, c: Math.hypot(a, bb), h: Math.atan2(bb, a) };
}

function fromOklch({ l, c, h }: Oklch): string {
	const a = c * Math.cos(h);
	const b = c * Math.sin(h);
	const l_ = (l + 0.3963377774 * a + 0.2158037573 * b) ** 3;
	const m_ = (l - 0.1055613458 * a - 0.0638541728 * b) ** 3;
	const s_ = (l - 0.0894841775 * a - 1.291485548 * b) ** 3;
	return toHex([
		toGamma(4.0767416621 * l_ - 3.3077115913 * m_ + 0.2309699292 * s_),
		toGamma(-1.2684380046 * l_ + 2.6097574011 * m_ - 0.3413193965 * s_),
		toGamma(-0.0041960863 * l_ - 0.7034186147 * m_ + 1.707614701 * s_),
	]);
}

/** The soft ink of a background at one lightness, before it is made readable. */
function softInk(background: Oklch, l: number): string {
	const hue = Math.min(TINT, background.c);
	const [a, b] = [(hue * Math.cos(background.h) + WARM.c * Math.cos(WARM.h)) / 2, (hue * Math.sin(background.h) + WARM.c * Math.sin(WARM.h)) / 2];
	return fromOklch({ l, c: Math.hypot(a, b), h: Math.atan2(b, a) });
}

/** A space color as a second ink: the same hue, brighter and stronger on a dark page,
 *  deeper on Paper, so a digit, a line or a frame drawn in it stands out of the text. */
export function spotInk(color: string, dark: boolean): string {
	const { c, h } = toOklch(color);
	return fromOklch(dark ? { l: 0.8, c: c * 1.35, h } : { l: 0.4, c: c * 1.4, h });
}

function luminance(hex: string): number {
	const [r, g, b] = channels(hex).map(toLinear) as Rgb;
	return 0.2126 * r + 0.7152 * g + 0.0722 * b;
}

/** WCAG contrast ratio, 1 to 21. */
export function contrast(a: string, b: string): number {
	const [hi, lo] = [luminance(a), luminance(b)].sort((x, y) => y - x) as [number, number];
	return (hi + 0.05) / (lo + 0.05);
}

/** The lightest a background may be (OKLCH lightness): darker than this
 *  stays easy on the eyes. */
const MAX_BACKGROUND_L = 0.3;

/** A picked color made dark enough for the app: its lightness capped (hue
 *  kept), then stepped darker until secondary text reads on it and on the
 *  surfaces it implies (`surfaces`, from the same background). */
export function darkBackground(color: string, surfaces: (background: string) => readonly string[]): string {
	const start = toOklch(color);
	let background = start.l > MAX_BACKGROUND_L ? fromOklch({ ...start, l: MAX_BACKGROUND_L, c: start.c * (MAX_BACKGROUND_L / start.l) }) : color;
	while (!inkReaches(background, "muted", surfaces(background))) background = shiftHex(background, -4);
	return background;
}

/** The accent: a pale tint of the background's hue (the soft ink when it
 *  has none), readable as text on the background. */
export function tintFor(background: string): string {
	const bg = toOklch(background);
	const tinted = bg.c < 0.01 ? softInk(bg, 0.86) : fromOklch({ l: 0.82, c: 0.08, h: bg.h });
	return reach(tinted, [background], LEVELS.text.min);
}

/** `color` moved in small steps away from the background (lighter on a
 *  dark one, darker on a light one), keeping its hue, until it has `min`
 *  contrast on every surface. Stops at white or black. `surfaces[0]` is the
 *  background. */
function reach(color: string, surfaces: readonly string[], min: number): string {
	const start = toOklch(color);
	const lighter = luminance(surfaces[0]!) < 0.4;
	let out = color;
	for (let l = start.l; !surfaces.every((s) => contrast(out, s) >= min); ) {
		l += lighter ? 0.01 : -0.01;
		if (l >= 1) return "#ffffff";
		if (l <= 0) return "#000000";
		// The tint fades as the color nears white or black, so it stays in gamut.
		out = fromOklch({ l, c: start.c * Math.min(1, lighter ? (1 - l) / (1 - start.l) : l / start.l), h: start.h });
	}
	return out;
}

/** One ink level for a background, readable on it and on the given panels. */
export function inkFor(background: string, level: InkLevel, panels: readonly string[] = []): string {
	const spec = LEVELS[level];
	return reach(softInk(toOklch(background), spec.l), [background, ...panels], spec.min);
}

/** True when this level can meet its minimum on the background and every panel. */
function inkReaches(background: string, level: InkLevel, panels: readonly string[] = []): boolean {
	const ink = inkFor(background, level, panels);
	return [background, ...panels].every((s) => contrast(ink, s) >= LEVELS[level].min);
}

/** A color used as text or a mark (bold, italic, right, wrong, the ramps)
 *  made readable on the background and its panels: unchanged when it
 *  already is, else moved away from the background with the same hue. */
export function readableAccent(color: string, background: string, panels: readonly string[] = []): string {
	return reach(color, [background, ...panels], LEVELS.muted.min);
}
