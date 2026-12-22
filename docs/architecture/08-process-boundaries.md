## 8. Process boundaries

godspeed is one app process, `godspeed-app` (`crates/app`). It draws the screens and runs every service in the same process, on a tokio runtime of its own (`crates/app/src/start.rs`). No HTTP server starts. The one way in from outside is the single-instance channel below. Data folder and environment variables: [rust-server.md](../rust-server.md).

| Part | What it does |
|---|---|
| Single instance (`crates/app/src/os/single_instance.rs`) | a second launch on the same data folder hands off to the running app and exits. On the Mac and Linux the channel is a socket file in the data folder, private to the learner's account, which also takes the terminal command's chats ([8.3](08.3-the-terminal-command.md)). On Windows it is a port on this computer only, with a token from a file in the data folder, and takes nothing but the hand-off |
| Data lock | advisory lock on data folder (`base::data_lock`) keeps a second app off same data |
| Shell link (`crates/shell-rpc`) | the message types between the services and the app's window and system actions: `notify`, `show_window`, the menu bar countdown, and the `demo` check. They travel as typed Rust messages over an in-process channel (`crates/app/src/os/shell_bridge.rs`), with request variants carrying a typed oneshot reply sender. A run with no link (the self-test) skips them |
| The learner's agent | Claude Code or Codex, started by `gs_runtime` as child processes of the app, never read from or written to except through their own protocols ([8.1](08.1-the-outside-agent-boundary.md)) |
| Web views (`crates/app/src/browser`) | an installed plugin's page and a teacher's demo each run in a window of their own that holds the system web view. The page may load only its own address, opens no other window, downloads nothing and keeps no cookie or storage ([8.2](08.2-plugins.md)). The same web view runs the demo checks, hidden (`browser/headless_probe.rs`), and refuses a demo the browser's storage as the shown window does |
| Log | an installed app opened outside a terminal writes its stderr to `logs/main.log` beside the data folder (`crates/app/src/os/log_file.rs`); a panic writes its backtrace there (`gs_base::crash`) |

The window opens after `start` has the services running. The first launch shows onboarding in place of the app (`crates/app/src/pages/onboarding.rs`, chosen by `boot_info`). The startup sound plays behind its own Startup sound switch (`crates/app/src/frame/sound.rs`).
