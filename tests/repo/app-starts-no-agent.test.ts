/**
 * The gpui app sets no agent working: its teacher is scripted, and an agent started on a copy of
 * the data can reach the real godspeed's tool server. So the code the app builds calls none of the
 * services' steps that start the teacher's agent, at once or through a job they wake.
 */
import assert from "node:assert/strict";
import { describe, it } from "node:test";
import { appSources } from "./rust-source.ts";

/** The services' calls that set the teacher's agent working. */
const STARTS_AN_AGENT = [
	// The server's start: the mocks waiting on the teacher, the agent's health check (also asked
	// for by its view), and the lessons' catch-up.
	"ask_waiting_mocks",
	"check_health",
	"health_view",
	"use_runtime",
	"start_login",
	"start_update",
	"catch_up",
	// A lesson's notes pass, queued when the window leaves a lesson.
	"queue_lesson",
	"lesson_left",
	"send_waiting",
	// A lesson's turn, and the jobs a read of them wakes.
	"handle_chat_input",
	"list_jobs",
	"list_all_jobs",
	"activity_feed",
];

describe("the gpui app", () => {
	it("calls none of the services' steps that set the teacher's agent working", () => {
		const app = appSources().filter(({ file }) => file.startsWith("crates/app/"));
		assert.ok(app.some(({ file }) => file === "crates/app/src/start.rs"), "the app's start is not among the files read");
		const calls = app.flatMap(({ file, code }) => STARTS_AN_AGENT.filter((name) => new RegExp(`\\b${name}\\b`).test(code)).map((name) => `${file}: ${name}`));
		assert.deepEqual(calls, []);
	});
});
