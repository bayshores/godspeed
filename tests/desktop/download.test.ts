import assert from "node:assert/strict";
import { describe, it, type TestContext } from "node:test";
import { download } from "../../scripts/download.mjs";

const URL_ASKED = "https://files.example/model.bin";

/** `fetch` gives `answers` in turn (a status, or a network error's reason), and every wait passes at once. */
function network(t: TestContext, answers: (number | string)[]) {
	const waits: number[] = [];
	const lines: string[] = [];
	const left = [...answers];
	t.mock.method(globalThis, "fetch", async () => {
		const answer = left.shift();
		if (typeof answer === "number") return new Response("the bytes", { status: answer });
		throw new TypeError("fetch failed", { cause: new Error(answer ?? "asked once too often") });
	});
	t.mock.method(globalThis, "setTimeout", (done: () => void, ms: number) => {
		waits.push(ms);
		done();
	});
	t.mock.method(console, "log", (line: string) => {
		lines.push(line);
	});
	return { waits, lines, left };
}

describe("download", () => {
	it("tries again after a network error, a 5xx and a 429 answer, and says so", async (t) => {
		const { waits, lines, left } = network(t, ["Connect Timeout Error", 503, 429, 200]);
		assert.equal((await download("fetch-test", URL_ASKED)).toString(), "the bytes");
		assert.deepEqual(waits, [2_000, 5_000, 10_000]);
		assert.deepEqual(lines, [
			`[fetch-test] ${URL_ASKED}: Connect Timeout Error. Trying again in 2 seconds.`,
			`[fetch-test] ${URL_ASKED}: HTTP 503. Trying again in 5 seconds.`,
			`[fetch-test] ${URL_ASKED}: HTTP 429. Trying again in 10 seconds.`,
		]);
		assert.deepEqual(left, []);
	});

	it("gives up after the sixth try with the last reason", async (t) => {
		const { waits, left } = network(t, [500, 504, 504, 504, 504, "Connect Timeout Error", 200]);
		await assert.rejects(download("fetch-test", URL_ASKED), { message: `${URL_ASKED}: Connect Timeout Error` });
		assert.deepEqual(waits, [2_000, 5_000, 10_000, 30_000, 60_000]);
		assert.deepEqual(left, [200]);
	});

	it("never asks again after another 4xx answer", async (t) => {
		const { waits, left } = network(t, [404, 200]);
		await assert.rejects(download("fetch-test", URL_ASKED), { message: `${URL_ASKED}: HTTP 404` });
		assert.deepEqual(waits, []);
		assert.deepEqual(left, [200]);
	});
});
