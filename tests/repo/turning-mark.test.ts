/**
 * A turning mark has one way: `marks::spinner` (`kit/marks.rs`), which turns steadily. The Kit's own
 * spinner speeds up and slows down on every turn, which reads as a ratchet, so no other code builds
 * it (`Spinner::new(`).
 */
import assert from "node:assert/strict";
import { describe, it } from "node:test";
import { appSources } from "./rust-source.ts";

const HOME = "crates/app/src/kit/marks.rs";

describe("the turning mark", () => {
	it("is built only by marks::spinner", () => {
		const own = appSources()
			.filter(({ file, code }) => file !== HOME && code.includes("Spinner::new("))
			.map(({ file }) => file);
		assert.deepEqual(own, [], `Build a turning mark with kit::marks::spinner, which turns steadily:\n${own.join("\n")}`);
	});
});
