/**
 * The settings pure layers: the appearance → CSS-variable mapping, the
 * background-derived palette, the Teaching section's
 * compose helpers (the replace-whole PUT).
 */

import assert from "node:assert/strict";
import fs from "node:fs";
import { describe, it } from "node:test";
import {
	appearanceToWrite,
	appearanceVars,
	BACKGROUND_PRESETS,
	derivedPalette,
	GRAPHITE,
	PAPER,
	readableBackground,
	resolveAppearance,
	staleVarNames,
} from "../../src/frontend/components/settings/appearance-model.ts";
import { contrast } from "../../src/shared/core/ink.ts";
import {
	areaEdited,
	areaParts,
	composeGraphTools,
	composeQuizStyle,
	composeRules,
	composeTool,
} from "../../src/frontend/components/settings/teaching-model.ts";
import { TEACHING_AREAS, type AgentSettings, type PromptSegmentInfo } from "../../src/shared/core";

describe("resolveAppearance — delta over factory", () => {
	it("absent everything = the factory view", () => {
		const a = resolveAppearance(undefined);
		assert.equal(a.background, null);
		assert.equal(a.fontFamily, null);
		assert.equal("proseFontSize" in a, false);
		assert.equal("mdRendering" in a, false);
	});

	it("explicit deltas win field-by-field", () => {
		const a = resolveAppearance({ fontFamily: "Iowan Old Style" });
		assert.equal(a.fontFamily, "Iowan Old Style");
		assert.equal(a.background, null);
	});
});

describe("derivedPalette — every surface and text color follows the background", () => {
	it("a dark background steps surfaces up and keeps light text", () => {
		const p = derivedPalette("#141414");
		assert.equal(p["--background"], "#141414");
		assert.equal(p["--card"], "#1c1c1c");
		assert.equal(p["--accent"], "#2a2a2a");
		assert.equal(p["--border"], "#434343");
		assert.equal(p["--foreground"], "#d0cec8", "soft ink, never white");
		assert.equal(p["--lh-sheet"], p["--card"], "a sheet and a panel are one step above the page");
		assert.equal(p["--primary-foreground"], "#141414", "primary buttons take the background as their text");
		assert.equal(p["--lh-tint"], "#d4d1ca", "a gray background gets the soft ink as its accent");
	});

	it("the accent is a pale tint of the background's hue", () => {
		const tint = derivedPalette("#0d1320")["--lh-tint"]!;
		const [r, g, b] = [1, 3, 5].map((i) => parseInt(tint.slice(i, i + 2), 16));
		assert.ok(b! > r! && b! > g!, `Midnight's accent leans blue: ${tint}`);
		assert.ok(contrast(tint, "#0d1320") >= 7, "and reads as text");
	});

	it("OLED black derives the redesign's panel / tone / tone-2", () => {
		const p = derivedPalette("#000000");
		assert.equal(p["--card"], "#080808");
		assert.equal(p["--accent"], "#161616");
		assert.equal(p["--border"], "#2f2f2f");
	});

	it("channels clamp at 255", () => {
		assert.equal(derivedPalette("#0000ff")["--card"], "#0808ff");
	});

	it("3-digit hex expands", () => {
		assert.equal(derivedPalette("#123")["--card"], "#192a3b"); // 11 22 33 each +8
	});

	it("Paper is light with ink text and an ink top bar", () => {
		const p = derivedPalette(PAPER);
		assert.equal(p["--foreground"], "#24231f");
		assert.equal(p["--lh-bar"], "#24231f");
		assert.equal(p["--lh-tint"], "#24231f", "the main button is ink");
		assert.ok(contrast(p["--lh-bar-ink"]!, p["--lh-bar"]!) >= 7);
	});

	it("a sheet's outline is ink on Paper and the quiet text grey on a dark background; a pale space block washes to white or black", () => {
		const paper = derivedPalette(PAPER);
		assert.deepEqual([paper["--lh-line"], paper["--lh-space-wash"]], [paper["--foreground"], "#ffffff"]);
		const night = derivedPalette("#1b1b19");
		assert.deepEqual([night["--lh-line"], night["--lh-space-wash"]], [night["--lh-ink-3"], "#000000"]);
	});

	it("a dark background gets a top bar a step darker than the page", () => {
		assert.equal(derivedPalette("#1b1b19")["--lh-bar"], "#0f0f0d");
		assert.equal(derivedPalette("#000000")["--lh-bar"], "#000000");
	});

	it("Graphite's palette is the stylesheet's default", () => {
		const css = fs.readFileSync("src/frontend/globals.css", "utf-8");
		const root = css.slice(css.indexOf(":root {"), css.indexOf("}", css.indexOf(":root {")));
		const declared = new Map([...root.matchAll(/(--[\w-]+):\s*([^;]+);/g)].map((m) => [m[1]!, m[2]!.trim()]));
		// The shadcn aliases the stylesheet leaves out fall back on their own; every lh token is declared.
		const palette = Object.entries(derivedPalette(GRAPHITE)).filter(([name]) => name.startsWith("--lh-") || declared.has(name));
		for (const [name, value] of palette) assert.equal(declared.get(name), value, name);
		// The page starts dark, before the saved appearance is read.
		assert.match(fs.readFileSync("src/frontend/index.html", "utf-8"), /<html[^>]*class="dark"/);
	});

	it("a pop-up on Paper is the bar's dark: its own status colors and strongest ink read at 4.5 on it", () => {
		const css = fs.readFileSync("src/frontend/globals.css", "utf-8");
		const start = css.indexOf(":root:not(.dark) .lh-popup {");
		const declared = new Map([...css.slice(start, css.indexOf("}", start)).matchAll(/(--[\w-]+):\s*(#[0-9a-f]{6});/g)].map((m) => [m[1]!, m[2]!]));
		const p = derivedPalette(PAPER);
		const [bar, ink] = [p["--lh-bar"]!, p["--lh-bar-ink"]!];
		// A pop-up's card and accent, as .lh-popup mixes them: the bar's ink into the bar.
		const mixed = (share: number) => `#${[1, 3, 5].map((i) => Math.round(parseInt(ink.slice(i, i + 2), 16) * share + parseInt(bar.slice(i, i + 2), 16) * (1 - share)).toString(16).padStart(2, "0")).join("")}`;
		const surfaces = [bar, mixed(0.08), mixed(0.14)];
		const names = ["--lh-ink-max", "--destructive", ...Object.keys(p).filter((k) => /^--lh-(ans|ramp)-/.test(k))];
		for (const name of names) {
			assert.ok(declared.has(name), `${name} is set for a pop-up on Paper`);
			for (const surface of surfaces) assert.ok(contrast(declared.get(name)!, surface) >= 4.5, `${name} on ${surface}`);
		}
	});

	it("on every preset, text reads at 4.5, the status colors read as text and edges show at 3", () => {
		for (const { name, color } of BACKGROUND_PRESETS) {
			const p = derivedPalette(color ?? GRAPHITE);
			const surfaces = [p["--background"]!, p["--card"]!, p["--accent"]!];
			const min = (ink: string, on: readonly string[]) => Math.min(...on.map((s) => contrast(ink, s)));
			for (const level of ["--foreground", "--lh-ink-body", "--muted-foreground"]) {
				assert.ok(min(p[level]!, surfaces) >= 4.5, `${name} ${level}`);
			}
			assert.ok(min(p["--lh-ink-3"]!, surfaces) >= 4.5, `${name} ink-3`);
			for (const status of Object.keys(p).filter((k) => /^--(lh-(ans|conf|ramp)-|destructive)/.test(k))) {
				assert.ok(min(p[status]!, surfaces) >= 4.5, `${name} ${status}`);
				assert.ok(contrast(p["--background"]!, p[status]!) >= 4.5, `${name} text-background on a ${status} fill`);
			}
			assert.ok(min(p["--lh-edge"]!, [p["--background"]!, p["--card"]!]) >= 3, `${name} edge`);
			for (let n = 1; n <= 8; n++) {
				assert.ok(min(p[`--lh-spot-${n}`]!, surfaces) >= 4.5, `${name} second ink ${n}`);
				assert.ok(contrast(p["--lh-on-space"]!, p[`--lh-space-${n}`]!) >= 4.5, `${name} words on space color ${n}`);
			}
		}
	});
});

describe("readableBackground — a picked color is made dark enough for the app", () => {
	it("leaves every preset alone", () => {
		for (const { color } of BACKGROUND_PRESETS) if (color) assert.equal(readableBackground(color), color);
	});

	it("darkens a light or mid color, keeping its hue, until secondary text reads on its tone", () => {
		for (const picked of ["#777777", "#3366cc", "#ff0000", "#f4f1ea", "#ffffff"]) {
			const bg = readableBackground(picked);
			assert.ok(contrast("#ffffff", bg) > contrast("#ffffff", picked), `${picked} gets darker`);
			const p = derivedPalette(bg);
			assert.ok(contrast(p["--muted-foreground"]!, p["--accent"]!) >= 4.5, `${picked} → ${bg}`);
		}
		const [r, , b] = [1, 3, 5].map((i) => parseInt(readableBackground("#3366cc").slice(i, i + 2), 16));
		assert.ok(b! > r!, "blue stays blue");
	});

	it("Paper, the one light pick, keeps its own palette", () => {
		assert.equal(readableBackground(PAPER), PAPER);
		assert.deepEqual(appearanceVars(resolveAppearance({ background: PAPER })), derivedPalette(PAPER));
	});

	it("is what appearanceVars paints (the saved choice stays as picked)", () => {
		const vars = appearanceVars(resolveAppearance({ background: "#777777" }));
		assert.equal(vars["--background"], readableBackground("#777777"));
	});
});

describe("appearanceVars — the mapping the provider applies", () => {
	it("factory appearance: no token moves", () => {
		const vars = appearanceVars(resolveAppearance(undefined));
		assert.deepEqual(Object.keys(vars), []);
	});

	it("full delta: every knob lands on its token", () => {
		const vars = appearanceVars(
			resolveAppearance({
				background: "#101820",
				fontFamily: "Georgia",
			}),
		);
		assert.equal(vars["--background"], "#101820");
		assert.equal(vars["--card"], "#182028", "raised +8 per channel: 10→18, 18→20, 20→28");
		assert.equal(vars["--font-prose"], `"Georgia", var(--font-literata), Georgia, serif`);
	});

	it("an older record's heading weight and bold and italic colors no longer apply, and a write drops them", () => {
		const old = { mdRendering: { headingWeight: 800, boldColor: "#ff8080", italicColor: "#00ff00" } } as never;
		const vars = appearanceVars(resolveAppearance(old));
		for (const name of ["--lh-heading-weight", "--lh-ink-strong", "--lh-ink-italic"]) assert.equal(vars[name], undefined, name);
		assert.deepEqual(vars, {});
		assert.deepEqual(appearanceToWrite(old), {});
		assert.deepEqual(appearanceToWrite(undefined), {});
	});
});

describe("staleVarNames — the removal half of application (resets revert)", () => {
	it("a full delta applied, then factory: every delta-only name goes stale", () => {
		const fullDelta = appearanceVars(
			resolveAppearance({
				background: "#101820",
				fontFamily: "Georgia",
			}),
		);
		const applied = Object.keys(fullDelta);
		const factory = appearanceVars(resolveAppearance(undefined));
		const stale = staleVarNames(applied, factory);
		assert.ok(stale.includes("--background"));
		assert.ok(stale.includes("--font-prose"));
	});

	it("an empty background commit (null = factory) frees the palette vars", () => {
		const withBg = appearanceVars(resolveAppearance({ background: "#101010" }));
		const emptied = appearanceVars(resolveAppearance({ background: null }));
		const stale = staleVarNames(Object.keys(withBg), emptied);
		assert.ok(stale.includes("--background"));
		assert.ok(stale.includes("--card"), "the derived palette follows the background out");
		assert.equal(emptied["--background"], undefined);
	});

	it("no previous applications → nothing stale", () => {
		assert.deepEqual(staleVarNames([], appearanceVars(resolveAppearance(undefined))), []);
	});
});

describe("Teaching compose helpers — the replace-whole PUT body", () => {
	const before: AgentSettings = { tools: { demo: false }, rules: { voice: ["No jokes"] }, graphTools: { enabled: true } };

	it("composeTool sets one tool and carries the rest verbatim", () => {
		const after = composeTool(before, "visual", false);
		assert.deepEqual(after.tools, { demo: false, visual: false });
		assert.deepEqual(after.rules, before.rules);
		assert.deepEqual(after.graphTools, before.graphTools);
	});

	it("composeQuizStyle: free recall writes explain:true, multiple choice explain:false", () => {
		assert.equal(composeQuizStyle(before, "free").tools?.explain, true);
		assert.equal(composeQuizStyle(before, "choice").tools?.explain, false);
		assert.equal(composeQuizStyle(before, "free").tools?.demo, false, "other tools carry over");
	});

	it("composeGraphTools replaces only the graph-tools switch", () => {
		const after = composeGraphTools(before, false);
		assert.deepEqual(after.graphTools, { enabled: false });
		assert.deepEqual(after.tools, before.tools);
	});

	it("composeRules replaces one area; an emptied area is dropped", () => {
		const added = composeRules(before, "facts", ["Cite the textbook"]);
		assert.deepEqual(added.rules, { voice: ["No jokes"], facts: ["Cite the textbook"] });
		assert.deepEqual(composeRules(added, "voice", []).rules, { facts: ["Cite the textbook"] });
		assert.deepEqual(composeRules(undefined, "voice", ["Short answers"]).rules, { voice: ["Short answers"] });
	});

	it("areaParts keeps the area's order and skips parts the prompt doesn't have", () => {
		const area = TEACHING_AREAS.find((a) => a.id === "facts");
		assert.ok(area);
		const seg = (path: string): PromptSegmentInfo => ({ path, sourceText: "", overrideText: null, shared: true });
		const segments = [seg("teacher/40-jobs.md"), seg("shared/15-accuracy.md"), seg("shared/10-voice.md")];
		assert.deepEqual(
			areaParts(area, segments).map((s) => s.path),
			["shared/15-accuracy.md", "teacher/40-jobs.md"],
		);
	});

	it("areaEdited is true only when one of the area's own parts has a saved version", () => {
		const area = TEACHING_AREAS.find((a) => a.id === "facts")!;
		const seg = (path: string, overrideText: string | null): PromptSegmentInfo => ({ path, sourceText: "", overrideText, shared: true });
		assert.equal(areaEdited(area, [seg("shared/15-accuracy.md", null), seg("shared/10-voice.md", "mine")]), false);
		assert.equal(areaEdited(area, [seg("shared/15-accuracy.md", "mine")]), true);
	});
});
