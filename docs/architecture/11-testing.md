## 11. Testing

Tests are deterministic and use no network.

- The agent is a stand-in: `gs_runtime::fake::FakeAgent` plays a script of turns, one per session or by the session's instructions (`push_for`), and keeps everything godspeed sent it.
- App clock (`gs_base::clock`) can be moved.
- Pure logic in `crates/core` takes slices and returns values directly (no mock store ports); service tests run real stores over a scratch data folder.
- Where output must stay fixed (formatting, ranking, merging, texts), a Rust test replays a recorded golden file in the crate's `tests/golden/`.
- The app's screens are checked by the layout gate, tests of `gs-app` that draw every screen without a visible window ([checks.md](../checks.md)).

Test layout, golden files and contract scenarios: [development.md](../development.md) and [rust-server.md](../rust-server.md). `npm run check` must pass before a change is done.
