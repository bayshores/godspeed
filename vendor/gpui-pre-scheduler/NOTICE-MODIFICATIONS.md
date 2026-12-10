# Changes made for godspeed

This folder is gpui-pre-scheduler 0.3.14 from crates.io (Zed's `scheduler` crate, Apache-2.0, see `LICENSE-APACHE`), changed by the godspeed project. Every changed file starts with a line that says so, and each change is marked `Modified for godspeed`. How to redo the changes on a newer gpui-pre is in the godspeed repo's `docs/gpui-vendored.md`.

## No lock order deadlock in the test scheduler

A test that let its app park, and woke a gpui task from another thread (a tokio task done, a channel sent to), could hang forever as its app shut down. The timed block in `App::shutdown` locked the scheduler's random generator and then its state, while the other thread scheduling the woken task locked the state and then the random generator. Each thread waited for the lock the other held. Zed fixed it upstream in https://github.com/zed-industries/zed/pull/66886; this is the same change, kept until GPUI Kit moves to a gpui-pre that has it.

| Where | Change |
|---|---|
| `src/test_scheduler.rs` | `TestScheduler::block_until` reads `timeout_ticks` and lets the state go before it locks the random generator, so every place takes the two locks in the same order. |
| `src/tests.rs` | Zed's test `test_block_with_timeout_does_not_deadlock_with_off_thread_scheduling`: a second thread schedules tasks while the test thread does timed blocks, and a watchdog fails the test after 60 seconds instead of letting it hang. |
