/**
 * A removed thing is named nowhere. A comment, a doc line, a test's name or a text that still
 * speaks of it says something false, and no other check reads prose for that. Removing a
 * feature adds the words a reader would write for it to GONE.
 */
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { readFileSync } from "node:fs";
import path from "node:path";
import { describe, it } from "node:test";

const root = path.resolve(import.meta.dirname, "../..");
const TEXT = /\.(?:ts|tsx|js|mjs|cjs|rs|css|html|md|json|toml|sh)$/;
/** What each version did is told with the names of its day; boards are pictures of their day. */
const HISTORY = /^(?:crates\/core\/src\/records\/changelog\.json$|docs\/design\/)/;
const SELF = "tests/repo/gone-things.test.ts";

/** The words for each removed thing, and what a line that reaches for them says now. */
const GONE: { words: RegExp; say: string }[] = [
	{ words: /(?<![a-z])panel(?:'s |[ _])chats?(?![a-z])/i, say: "the Ask page's chat (the teacher's panel is Activity only)" },
	{ words: /\bpanel's (?:writing row|list)\b/i, say: "the Ask page's writing row or the chats' list (the teacher's panel is Activity only)" },
	{ words: /\beither window\b/i, say: "the window (the app has one window)" },
	{ words: /\bchat(?:'s own)? window\b|\bpop(?:ped)? out\b/i, say: "nothing (a chat has no window of its own)" },
	{ words: /\b(?:src|tests)\/(?:frontend|shared)\b|\bcrates\/(?:shell|server)(?![\w-])|\bgs-(?:shell|server)(?![\w-])/, say: "the gpui app's own file (the React screens, the Tauri shell and the HTTP server are deleted)" },
	{ words: /\bnpm run (?:layout|lint|dev|build|desktop:\w+)\b/, say: "a command that exists (the old app's npm commands are deleted)" },
	{ words: /\b(?:GET|POST|PUT|PATCH|DELETE) \/api\//, say: "the service function (the app calls the services directly; no route exists)" },
	{ words: /\bIntel (?:chip|Macs?(?! OS X))\b|\bmac-intel\b|\bmacos-\d+-intel\b|darwin-x86_64|x86_64-apple-darwin|\bosx-x64\b|\bmac-x64\b/i, say: "nothing (godspeed has no Intel Mac build)" },
];

/** The lines of `text` that name a removed thing, each as "<line number>: say <what>". */
function goneIn(text: string): string[] {
	return text.split("\n").flatMap((line, i) => GONE.filter((gone) => gone.words.test(line)).map((gone) => `${i + 1}: say ${gone.say}`));
}

describe("a removed thing", () => {
	it("is named in no tracked file", () => {
		const files = execFileSync("git", ["ls-files"], { cwd: root, encoding: "utf-8" })
			.split("\n")
			.filter((file) => TEXT.test(file) && !HISTORY.test(file) && file !== SELF);
		const found = files.flatMap((file) => goneIn(readFileSync(path.join(root, file), "utf-8")).map((line) => `${file}:${line}`));
		assert.deepEqual(found, []);
	});

	it("is found in made-up lines, and a line that names none is not", () => {
		const lines = [
			"// The teacher panel's chat keeps its box.",
			"const chats = panel.chats;",
			"Pop out puts it in the chat window.",
			"The pop-out key's id.",
			"async fn a_panel_chat_keeps_its_mark() {}",
			"The model key sits in the panel's writing row.",
			"Close does nothing in either window.",
			"// Mirrors src/frontend/lib/api.ts, which crates/server serves.",
			"gs-shell-rpc is in crates/shell-rpc.",
			"Run npm run layout first.",
			"/// What GET /api/chats returns, read from the store's /api/chats folder.",
			"Intel Macs load it at run time.",
			'const UA = "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7)";',
			"- os: macos-26-intel",
			'archive: "pdfium-mac-x64.tgz",',
		];
		assert.deepEqual(goneIn(lines.join("\n")), [
			`1: say ${GONE[0]!.say}`,
			`3: say ${GONE[3]!.say}`,
			`5: say ${GONE[0]!.say}`,
			`6: say ${GONE[1]!.say}`,
			`7: say ${GONE[2]!.say}`,
			`8: say ${GONE[4]!.say}`,
			`10: say ${GONE[5]!.say}`,
			`11: say ${GONE[6]!.say}`,
			`12: say ${GONE[7]!.say}`,
			`14: say ${GONE[7]!.say}`,
			`15: say ${GONE[7]!.say}`,
		]);
	});
});
