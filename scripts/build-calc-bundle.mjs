/**
 * build-calc-bundle.mjs — build the writing boxes' calculator script.
 *
 * Bundles crates/app/src/writing/calc_bundle.ts with the Compute Engine into one script that sets
 * the global `GodspeedCalc`, and writes it gzipped beside its source, where calc_engine.rs embeds
 * it. Run it after changing the source or the engine's version, and commit what it writes.
 */
import * as fs from "node:fs";
import * as path from "node:path";
import * as zlib from "node:zlib";
import { build } from "esbuild";

const dir = path.resolve(import.meta.dirname, "..", "crates", "app", "src", "writing");
const result = await build({
	entryPoints: [path.join(dir, "calc_bundle.ts")],
	bundle: true,
	format: "iife",
	globalName: "GodspeedCalc",
	platform: "neutral",
	mainFields: ["module", "main"],
	minify: true,
	write: false,
});
const script = result.outputFiles[0].contents;
fs.writeFileSync(path.join(dir, "calc_bundle.js.gz"), zlib.gzipSync(script, { level: 9 }));
console.log(`[build-calc-bundle] wrote calc_bundle.js.gz (${script.length} bytes before gzip)`);
