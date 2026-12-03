/** Reads the table of docs/features.md, for the check of its rows and the teacher's tools. */
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import path from "node:path";

const root = path.resolve(import.meta.dirname, "../..");
const read = (file: string) => readFileSync(path.join(root, file), "utf-8");

export interface Row {
	feature: string;
	home: string;
	shownBy: string;
	madeBy: string;
	covers: string[];
	cells: number;
}

export const backticked = (text: string) => [...text.matchAll(/`([^`]+)`/g)].map((m) => m[1]!);

/** The rows of the table whose header starts with "| Feature |". */
export function rows(): Row[] {
	const lines = read("docs/features.md").split("\n");
	const start = lines.findIndex((line) => line.startsWith("| Feature |"));
	assert.ok(start >= 0, "docs/features.md has no table headed Feature");
	const out: Row[] = [];
	for (const line of lines.slice(start + 2)) {
		if (!line.startsWith("|")) break;
		const cells = line.trim().slice(1, -1).split("|").map((cell) => cell.trim());
		out.push({ feature: cells[0]!, home: cells[2] ?? "", shownBy: cells[3] ?? "", madeBy: cells[4] ?? "", covers: backticked(cells[5] ?? ""), cells: cells.length });
	}
	assert.ok(out.length > 50, "found too few rows; the reader is broken");
	return out;
}

/** The teacher's tools, by name. */
export const tools = (JSON.parse(read("crates/services/src/talk/tools.json")) as { name: string }[]).map((tool) => tool.name);
