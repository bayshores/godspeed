/**
 * Only crates/app/src/os/open.rs hands a link, file or folder to the system (`open`, `xdg-open`,
 * `explorer`, `rundll32`, gpui's `open_url`). Its `start` keeps the command under tests instead of
 * running it, so a check that presses Report a Bug or Show in Finder opens no browser tab or window
 * on the machine running the checks. Any other place must be listed in
 * tests/repo/exceptions/system-launch.json, with a test that never reaches it. A launcher named by
 * its full path (`/usr/bin/open`, `C:\Windows\explorer.exe`) counts the same.
 */
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import path from "node:path";
import { describe, it } from "node:test";
import { rustFiles, rustTokens } from "./rust-source.ts";

const root = path.resolve(import.meta.dirname, "../..");
const OWNER = "crates/app/src/os/open.rs";
const LAUNCHERS = new Set(["open", "xdg-open", "explorer", "rundll32"]);

/** True when the string literal `token`, raw or not, names a launcher, bare or by its full path. Windows reads a name in any letter case. */
function isLauncher(token: string): boolean {
	const name = /^(?:r#*)?"(?:[^"]*[\\/])?([^"\\/]+?)(?:\.exe)?"#*$/i.exec(token)?.[1];
	return name !== undefined && LAUNCHERS.has(name.toLowerCase());
}

/** Each launch in `text`: `Command::new("open")` and the like, and `.open_url(`. */
function launches(text: string): string[] {
	const tokens = rustTokens(text).map((token) => token.text);
	const found: string[] = [];
	tokens.forEach((token, i) => {
		const call = tokens.slice(i, i + 6).join("");
		if (token === "Command" && call.startsWith("Command::new(") && isLauncher(tokens[i + 5] ?? "")) found.push(`Command::new(${tokens[i + 5]})`);
		if (token === "." && tokens[i + 1] === "open_url" && tokens[i + 2] === "(") found.push(".open_url(");
	});
	return found;
}

describe("system launches", () => {
	it("reads a launcher call and leaves other commands alone", () => {
		assert.deepEqual(launches('let a = Command::new("open").arg(x); cx.open_url(&u); Command::new("git"); // Command::new("open")'), ['Command::new("open")', ".open_url("]);
		const byPath = ['Command::new("/usr/bin/open")', 'Command::new("/usr/bin/xdg-open")', 'Command::new("C:\\\\Windows\\\\explorer.exe")', 'Command::new(r"C:\\Windows\\Explorer.EXE")', 'Command::new(r#"RUNDLL32"#)'];
		assert.deepEqual(launches(byPath.join("; ")), byPath, "a launcher by its full path is one too");
		assert.deepEqual(launches('Command::new("/usr/bin/opener"); Command::new("reopen")'), [], "a name that only holds a launcher's name is not one");
	});

	it("go only through os/open.rs, apart from the listed places", () => {
		const allowed = JSON.parse(readFileSync(path.join(root, "tests/repo/exceptions/system-launch.json"), "utf-8")) as Record<string, number>;
		const found: Record<string, string[]> = {};
		for (const { file, text, testOnly } of rustFiles()) {
			if (testOnly || file === OWNER) continue;
			const own = launches(text);
			if (own.length > 0) found[file] = own;
		}
		for (const [file, own] of Object.entries(found)) {
			assert.ok(own.length <= (allowed[file] ?? 0), `${file}: hand links, files and folders to the system through ${OWNER}, whose start keeps them under tests: ${own.join(" | ")}`);
		}
		for (const [file, count] of Object.entries(allowed)) {
			assert.equal(found[file]?.length ?? 0, count, `${file} is listed ${count} times in system-launch.json but has ${found[file]?.length ?? 0}: lower the list`);
		}
	});
});
