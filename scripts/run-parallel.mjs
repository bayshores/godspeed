/**
 * run-parallel.mjs: run multiple npm scripts in parallel, failing if any exits non-zero.
 *
 *   node scripts/run-parallel.mjs typecheck test deadcode
 */
import { spawn } from "node:child_process";

const scripts = process.argv.slice(2);
if (scripts.length === 0) {
	console.error("run-parallel: pass at least one npm script name");
	process.exit(2);
}

const useShell = process.platform === "win32";
const children = scripts.map((name) => {
	const child = spawn("npm", ["run", name], { stdio: ["ignore", "pipe", "pipe"], shell: useShell });
	const tag = `[${name}] `;
	const forward = (stream, target) => {
		let carry = "";
		stream.setEncoding("utf-8");
		stream.on("data", (chunk) => {
			carry += chunk;
			const lines = carry.split(/\r?\n/);
			carry = lines.pop() ?? "";
			for (const line of lines) target.write(`${tag}${line}\n`);
		});
		stream.on("end", () => {
			if (carry.length > 0) target.write(`${tag}${carry}\n`);
		});
	};
	forward(child.stdout, process.stdout);
	forward(child.stderr, process.stderr);
	const done = new Promise((resolve) => {
		child.on("error", (error) => {
			console.error(`${tag}failed to start: ${error.message}`);
			resolve(1);
		});
		child.on("close", (code, signal) => resolve(code ?? (signal ? 1 : 0)));
	});
	return { name, done };
});

const codes = await Promise.all(children.map((entry) => entry.done));
const failed = children.map((entry, index) => ({ name: entry.name, code: codes[index] ?? 1 })).filter((entry) => entry.code !== 0);
if (failed.length > 0) {
	console.error(`run-parallel: failed scripts: ${failed.map((entry) => `${entry.name} (${entry.code})`).join(", ")}`);
	process.exit(1);
}
