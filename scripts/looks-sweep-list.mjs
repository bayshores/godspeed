/**
 * Writes tests/repo/exceptions/looks-sweep-faults.json, the faults the looks sweep lets through, from
 * a run (docs/checks.md, Exceptions). Run the sweep with GS_LOOKS_FAULTS set to an empty folder,
 * then: node scripts/looks-sweep-list.mjs <folder> [--add] [--lower <file>]
 *
 * Only the passes the run wrote a file for are rewritten. An entry whose fault is gone is removed,
 * and one that measures better takes the better number. A number is never lowered on its own: a
 * fault that measures worse stays the sweep's failure. The owner may approve worse numbers: then
 * --lower <file> names those entries, one a line, and each takes its measured number. A new fault is
 * added only with --add. Either goes in a commit with a "Ratchet: looks-sweep-faults, <why>" line. A
 * hollow box, and a layout fault in a look, belong to no finding and are never listed.
 */
import { readdirSync, readFileSync, writeFileSync } from "node:fs";
import path from "node:path";

const LIST = path.resolve(import.meta.dirname, "../tests/repo/exceptions/looks-sweep-faults.json");
const TEXT_SIZES = ["smallest-text", "largest-text"];
/** A words color with at least this much saturation in every look it faults in is a status or spot color. */
const OWN_COLOR = 0.3;

/** The part of a fault its entry names, its finding's kind, and its contrast if it measures one. */
export function parseFault(fault) {
	const contrast = Number(/: ([0-9.]+) under /.exec(fault)?.[1] ?? /words ([0-9.]+) under /.exec(fault)?.[1] ?? Number.NaN);
	const measured = Number.isNaN(contrast) ? null : contrast;
	const words = /^words (\S+) at /.exec(fault);
	if (words) return { what: `words ${words[1]} at`, kind: "words", measured, element: words[1] };
	const key = /^(key \S+ \w+: (?:words|its tone))/.exec(fault);
	if (key) return { what: key[1], kind: "key", measured };
	const mark = /^(mark \S+ at x [-\d]+, y [-\d]+:)/.exec(fault);
	if (mark) return { what: mark[1], kind: "mark", measured };
	const at = fault.indexOf(" at x ");
	return { what: at < 0 ? fault : `${fault.slice(0, at)} at`, kind: fault.startsWith("hollow box") ? "hollow" : "layout", measured };
}

/** The contrast an entry's reason lists, as "Finding <n>, <contrast>: ..." does. */
function listedOf(why) {
	const head = /^Finding \d+, ([0-9.]+):/.exec(why);
	return head ? Number(head[1]) : null;
}

/** A contrast in whole hundredths, as the list writes it, so two numbers compare as written. */
const hundredths = (contrast) => Math.round(contrast * 100);

/** What follows the part's name and contrast in a fault: what it is held to and the colors seen. */
function detailOf(fault, what) {
	return fault.slice(what.length).replace(/^ ?x [-\d]+, y [-\d]+: /, "").replace(/^:? ?[0-9.]+ under /, "under ").trim();
}

/** Words whose every fault shows a saturated color: their own status or spot color (Finding 2). */
function ownColored(found) {
	const seen = new Map();
	for (const { fault } of found) {
		const ink = /^words (\S+) at .*\(words \[(\d+), (\d+), (\d+)\]/.exec(fault);
		if (!ink) continue;
		const [r, g, b] = [ink[2], ink[3], ink[4]].map(Number);
		const saturation = (Math.max(r, g, b) - Math.min(r, g, b)) / Math.max(r, g, b, 1);
		seen.set(ink[1], Math.min(seen.get(ink[1]) ?? 1, saturation));
	}
	return new Set([...seen].filter(([, least]) => least >= OWN_COLOR).map(([element]) => element));
}

/** The finding a new fault belongs to (docs/checks.md), or null for none. */
function findingOf({ kind, element }, pass, colored) {
	if (kind === "hollow") return null;
	if (kind === "mark") return 4;
	if (kind === "layout") return TEXT_SIZES.includes(pass) ? 3 : null;
	return kind === "words" && colored.has(element) ? 2 : 1;
}

/**
 * The list after a run of the passes `ran`, which found `found`, every fault as { pass, screen, fault }.
 * Returns the new list and what changed: entries removed, tightened and lowered, faults added, the
 * new faults left out (without `add`, or of no finding), and the names in `lower` refused because
 * they are not listed entries that measure worse.
 */
export function rewrite(list, { ran, found }, { add, lower = new Set() }) {
	const colored = ownColored(found);
	const groups = new Map();
	for (const { pass, screen, fault } of found) {
		const parsed = parseFault(fault);
		const name = `${pass} ${screen} ${parsed.what}`;
		const group = groups.get(name) ?? { pass, parsed, measured: null, details: [] };
		if (parsed.measured !== null) group.measured = Math.min(group.measured ?? Infinity, parsed.measured);
		const detail = ["words", "key", "mark"].includes(parsed.kind) ? detailOf(fault, parsed.what) : fault;
		if (!group.details.includes(detail)) group.details.push(detail);
		groups.set(name, group);
	}
	const next = {};
	const changed = { removed: [], tightened: [], lowered: [], added: [], left: [], refused: [] };
	for (const [name, why] of Object.entries(list)) {
		const pass = name.split(" ", 1)[0];
		const group = groups.get(name);
		if (!ran.has(pass)) next[name] = why;
		else if (!group) changed.removed.push(name);
		else {
			const listed = listedOf(why);
			const compared = listed !== null && group.measured !== null;
			const worse = compared && hundredths(group.measured) < hundredths(listed);
			if ((compared && group.measured > listed) || (worse && lower.has(name))) {
				next[name] = why.replace(/^(Finding \d+, )[0-9.]+:/, `$1${group.measured.toFixed(2)}:`);
				changed[worse ? "lowered" : "tightened"].push(name);
			} else next[name] = why;
		}
	}
	for (const [name, group] of groups) {
		if (name in list) continue;
		const finding = findingOf(group.parsed, group.pass, colored);
		if (!add || finding === null) {
			changed.left.push(name);
			continue;
		}
		const head = group.measured === null ? `Finding ${finding}` : `Finding ${finding}, ${group.measured.toFixed(2)}`;
		next[name] = `${head}: ${group.details.join("; ")}`;
		changed.added.push(name);
	}
	changed.refused = [...lower].filter((name) => !changed.lowered.includes(name));
	const sorted = Object.fromEntries(Object.entries(next).sort(([a], [b]) => a.localeCompare(b)));
	return { list: sorted, changed };
}

/** The passes a folder of fault files holds, one file a pass, and every fault, one "<screen>: <fault>" a line. */
function readRun(folder) {
	const files = readdirSync(folder).filter((file) => file.endsWith(".txt"));
	const ran = new Set(files.map((file) => path.basename(file, ".txt")));
	const found = files.flatMap((file) => {
		const pass = path.basename(file, ".txt");
		return readFileSync(path.join(folder, file), "utf-8")
			.split("\n")
			.filter((line) => line !== "")
			.map((line) => {
				const at = line.indexOf(": ");
				if (at < 0) throw new Error(`${file}: a line without a screen: ${line}`);
				return { pass, screen: line.slice(0, at), fault: line.slice(at + 2) };
			});
	});
	return { ran, found };
}

if (import.meta.url === `file://${process.argv[1]}`) {
	const [folder, ...flags] = process.argv.slice(2);
	const at = flags.indexOf("--lower");
	const lowerFile = at < 0 ? undefined : flags.splice(at, 2)[1];
	if (!folder || (at >= 0 && !lowerFile) || flags.some((flag) => flag !== "--add")) {
		console.error("usage: node scripts/looks-sweep-list.mjs <folder of fault files> [--add] [--lower <file of entry names>]");
		process.exit(2);
	}
	const run = readRun(folder);
	const lower = new Set(lowerFile === undefined ? [] : readFileSync(lowerFile, "utf-8").split("\n").filter((line) => line !== ""));
	const before = JSON.parse(readFileSync(LIST, "utf-8"));
	const { list, changed } = rewrite(before, run, { add: flags.includes("--add"), lower });
	if (changed.refused.length > 0) {
		console.error(`${changed.refused.length} names to lower are not listed entries that measure worse in this run; the list is unchanged:`);
		for (const name of changed.refused) console.error(`  ${name}`);
		process.exit(1);
	}
	writeFileSync(LIST, `${JSON.stringify(list, null, "\t")}\n`);
	console.log(`${run.ran.size} passes read: ${changed.removed.length} removed, ${changed.tightened.length} tightened, ${changed.lowered.length} lowered, ${changed.added.length} added`);
	for (const name of changed.lowered) console.log(`  lowered ${listedOf(before[name]).toFixed(2)} to ${listedOf(list[name]).toFixed(2)}: ${name}`);
	if (changed.left.length > 0) {
		console.log(`${changed.left.length} new faults not listed${flags.includes("--add") ? " (a hollow box or a layout fault in a look belongs to no finding)" : " (add them with --add and a Ratchet line)"}:`);
		for (const name of changed.left) console.log(`  ${name}`);
		process.exit(1);
	}
}
