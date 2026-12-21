import assert from "node:assert/strict";
import { describe, it } from "node:test";
import { parseTestList, partitionTests, selectShard } from "../../scripts/shard-cargo-test.mjs";

describe("shard-cargo-test", () => {
	it("parses terse cargo test listings and ignores non-test lines", () => {
		const raw = [
			"layout_check::looks_sweep::look_fog_start_blue: test",
			"layout_check::screens::home: test",
			"Some warning or summary line",
			"bench_something: benchmark",
			"alpha::one: test",
		].join("\n");
		assert.deepEqual(parseTestList(raw), [
			"alpha::one",
			"layout_check::looks_sweep::look_fog_start_blue",
			"layout_check::screens::home",
		]);
	});

	it("covers every test exactly once across all shards and balances looks_sweep tests", () => {
		const tests = [
			...Array.from({ length: 12 }, (_, i) => `layout_check::looks_sweep::look_${String(i).padStart(2, "0")}`),
			...Array.from({ length: 20 }, (_, i) => `other::test_${String(i).padStart(2, "0")}`),
		];
		const shards = partitionTests(tests, 3);
		assert.equal(shards.length, 3);
		const flattened = shards.flat();
		assert.equal(flattened.length, tests.length);
		assert.deepEqual([...new Set(flattened)].sort(), [...tests].sort());
		for (const shard of shards) {
			const sweepCount = shard.filter((name: string) => name.includes("looks_sweep::")).length;
			assert.equal(sweepCount, 4);
		}
		assert.deepEqual(selectShard(tests, 2, 3), shards[1]);
	});

	it("rejects invalid shard indices and counts", () => {
		assert.throws(() => selectShard(["a"], 0, 3));
		assert.throws(() => selectShard(["a"], 4, 3));
		assert.throws(() => selectShard(["a"], 1, 0));
	});
});
