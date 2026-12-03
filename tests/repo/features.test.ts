/**
 * docs/features.md lists every feature with the control that reaches it. This fails a row that is
 * not six cells or not made by the learner or the teacher, a teacher tool that is in no row, and a
 * name in a row's Covers that is no tool where only a tool belongs: every name of a row the teacher
 * makes, and a name with an underscore, which no key action or route has. It also fails a Shown by
 * file that is not in the layout checks, and a Home id whose parts are written nowhere in the app's
 * code, whole or part by part: as a string, a string built with `{…}` (`tab-{}`), or a menu row's
 * name.
 */
import assert from "node:assert/strict";
import { existsSync, readdirSync, readFileSync } from "node:fs";
import path from "node:path";
import { describe, it } from "node:test";
import { backticked, rows, tools } from "./features-table.ts";

const app = path.resolve(import.meta.dirname, "../../crates/app/src");
const checks = path.join(app, "layout_check");

/** Every string the app's code writes, outside the layout checks, with each `{…}` as `*`. */
function appStrings(): { whole: Set<string>; built: RegExp[] } {
	const whole = new Set<string>();
	const built: RegExp[] = [];
	const walk = (dir: string): void => {
		for (const entry of readdirSync(dir, { withFileTypes: true })) {
			const file = path.join(dir, entry.name);
			if (entry.isDirectory()) {
				if (file !== checks) walk(file);
			} else if (entry.name.endsWith(".rs")) {
				for (const match of readFileSync(file, "utf-8").matchAll(/"((?:[^"\\\n]|\\.)*)"/g)) {
					const text = match[1]!.replace(/\{[^}]*\}/g, "*");
					whole.add(text);
					// A menu row's id is its name, lowercase, with dashes for spaces (`kit/menu.rs`).
					whole.add(text.replace(/…$/, "").toLowerCase().replaceAll(" ", "-"));
					// A built string counts only with a few letters of its own, so `{}` alone matches nothing.
					if (text.includes("*") && /[a-z].*[a-z].*[a-z]/.test(text.replaceAll("*", ""))) {
						built.push(new RegExp(`^${text.split("*").map((part) => part.replace(/[.*+?^$()|[\]\\]/g, "\\$&")).join("[^:]+")}$`));
					}
				}
			}
		}
	};
	walk(app);
	return { whole, built };
}

describe("docs/features.md", () => {
	it("has six cells in every row and a made by that is learner or teacher", () => {
		const bad = rows().filter((row) => row.cells !== 6 || (row.madeBy !== "learner" && row.madeBy !== "teacher"));
		assert.deepEqual(
			bad.map((row) => row.feature),
			[],
			"These rows need exactly six cells (a | inside a cell splits it) and Made by learner or teacher.",
		);
	});

	it("covers every teacher tool", () => {
		const covered = new Set(rows().flatMap((row) => row.covers));
		const missing = tools.filter((name) => !covered.has(name));
		assert.deepEqual(missing, [], "Put each in the Covers cell of the row of the feature it is the home of, in backticks (a tool only the teacher itself uses goes in the row \"The agent's own tools\").");
	});

	it("names in Covers no tool that is gone", () => {
		const gone = rows().flatMap((row) =>
			row.covers.filter((token) => (row.madeBy === "teacher" || token.includes("_")) && !tools.includes(token)).map((token) => `${token} (row "${row.feature}")`),
		);
		assert.deepEqual(gone, [], "These are no teacher tool. Fix the typo, or remove the name if the tool is gone.");
	});

	it("names in Shown by a layout check that exists", () => {
		const missing = rows().flatMap((row) => backticked(row.shownBy).filter((file) => !existsSync(path.join(checks, file))).map((file) => `${file} (row "${row.feature}")`));
		assert.deepEqual(missing, [], "These are not in crates/app/src/layout_check/. Fix the name, or point the row at the check that draws its control.");
	});

	it("names in Home ids the app's code writes", () => {
		const { whole, built } = appStrings();
		// A `<…>` in the table is a part the app fills in, as `{…}` is in the code.
		const written = (part: string) => {
			const text = part.replace(/<[^>]*>/g, "*");
			return whole.has(text) || built.some((pattern) => pattern.test(text));
		};
		const unknown = rows().flatMap((row) =>
			backticked(row.home)
				.filter((id) => {
					const [kind, ...parts] = id.split(":");
					const shaped = kind === "reg" || (kind === "ctl" && parts.length === 2);
					// Ids are often joined from a page name and a thing (`ctl("home", "field")`), so each part may be written apart.
					return !shaped || !(written(parts.join(":")) || parts.every(written));
				})
				.map((id) => `${id} (row "${row.feature}")`),
		);
		assert.deepEqual(unknown, [], "No string in crates/app/src makes these ids. Write the id as the app makes it: ctl:<page>:<thing> or reg:<name>.");
	});
});
