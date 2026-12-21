/**
 * shard-cargo-test.mjs: run one deterministic, balanced shard of a crate's lib/bin tests in a
 * single `cargo test` process so thread-local text systems and headless renderers stay warm.
 *
 *   node scripts/shard-cargo-test.mjs <package> <shard-index-1-based> <shard-count>
 */
import { spawnSync } from "node:child_process";
import path from "node:path";
import { pathToFileURL } from "node:url";

/** Extracts test names from `cargo test -- --list --format terse` output. */
export function parseTestList(output) {
	return output
		.split(/\r?\n/)
		.map((line) => line.trim())
		.filter((line) => line.endsWith(": test"))
		.map((line) => line.slice(0, -": test".length))
		.sort();
}

/**
 * Partitions test names deterministically into `shardCount` shards.
 * `looks_sweep::` tests are spread round-robin first because they dominate runtime, then all
 * remaining tests are distributed round-robin.
 */
export function partitionTests(allTests, shardCount) {
	const unique = [...new Set(allTests)].sort();
	const shards = Array.from({ length: shardCount }, () => []);
	const sweeps = unique.filter((name) => name.includes("looks_sweep::"));
	const rest = unique.filter((name) => !name.includes("looks_sweep::"));
	let cursor = 0;
	for (const name of [...sweeps, ...rest]) {
		shards[cursor % shardCount].push(name);
		cursor += 1;
	}
	return shards;
}

/** Returns the 0-indexed partition for 1-based `shardIndex` out of `shardCount`. */
export function selectShard(allTests, shardIndex, shardCount) {
	if (!Number.isInteger(shardCount) || shardCount < 1) {
		throw new Error(`shard count must be a positive integer, got ${shardCount}`);
	}
	if (!Number.isInteger(shardIndex) || shardIndex < 1 || shardIndex > shardCount) {
		throw new Error(`shard index must be between 1 and ${shardCount}, got ${shardIndex}`);
	}
	return partitionTests(allTests, shardCount)[shardIndex - 1];
}

function main() {
	const [pkg, shardArg, totalArg] = process.argv.slice(2);
	const shardIndex = Number(shardArg);
	const shardCount = Number(totalArg);
	if (!pkg || !Number.isInteger(shardIndex) || !Number.isInteger(shardCount) || shardIndex < 1 || shardIndex > shardCount) {
		console.error("usage: node scripts/shard-cargo-test.mjs <package> <shard-index-1-based> <shard-count>");
		process.exit(2);
	}
	const list = spawnSync("cargo", ["test", "-p", pkg, "--", "--list", "--format", "terse"], {
		stdio: ["ignore", "pipe", "inherit"],
		encoding: "utf-8",
		maxBuffer: 64 * 1024 * 1024,
	});
	if (list.error || list.signal || (list.status ?? 1) !== 0) {
		console.error(`shard-cargo-test: failed to list tests for ${pkg}`);
		process.exit(list.status ?? 1);
	}
	const allTests = parseTestList(list.stdout ?? "");
	if (allTests.length === 0) {
		console.error(`shard-cargo-test: no tests listed for ${pkg}`);
		process.exit(1);
	}
	const shard = selectShard(allTests, shardIndex, shardCount);
	console.log(`shard-cargo-test: running shard ${shardIndex}/${shardCount} (${shard.length}/${allTests.length} tests) for ${pkg}`);
	if (shard.length === 0) return;
	const run = spawnSync("cargo", ["test", "-p", pkg, "--", "--exact", ...shard], {
		stdio: "inherit",
	});
	if (run.error || run.signal) {
		console.error(`shard-cargo-test: cargo test did not finish: ${run.error?.message ?? `stopped by ${run.signal}`}`);
		process.exit(1);
	}
	process.exit(run.status ?? 1);
}

if (process.argv[1] && import.meta.url === pathToFileURL(path.resolve(process.argv[1])).href) {
	main();
}
