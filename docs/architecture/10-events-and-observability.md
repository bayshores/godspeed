## 10. Events and observability

Logging is one tagged line per event on stderr, for example `[chat <id>]` on turn services, `[extraction <id>]` on the pipeline, `[job <id>]` on runners.

The activity feed shows running work: `services::jobs::observability` feeds the activity feed, shown in the teacher's sheet. It starts with what needs the learner and the Ask page chats that work, wait or have replied while their page is shut (from `all_sessions`, [8.1.8](08.1.8-the-ask-pages-chat.md#the-teachers-sheet)), then running jobs, extraction runs, deadline requests, recently failed jobs (a job the learner stopped is not one) and per-run usage in tokens, then the teacher's recent changes (changes that read the same, one after another, are one row with a count). Stop on a row calls `abort_job`, `abort_extraction` or `abort_turn`.

### 10.1 The events bus

The app learns of changes by push, not polling, over one in-process bus.

- The `Events` bus (`crates/base/src/events.rs`) is `gs_services::App`'s `events`; every service emits on it.
- A screen subscribes with `bridge::on_event` (`crates/app/src/bridge.rs`), naming the kinds it reads again on. It subscribes before its first read, so a change during that read is not missed.
- An event says only that something changed, plus a key like `chatId`; every consumer then reads fresh data from the services (`bridge::read`, which runs the read off the main thread and hands the result back to the view).
- The bus gives every subscriber its own unbounded queue, so a slow reader never blocks an emitter. A gone subscriber is dropped on the next emit.

### 10.2 Event kinds

List: `EventKind` in `crates/base/src/events.rs`.

| Event | Payload | Emitted when |
|---|---|---|
| `turn-started` | `{chatId, turn}` | `begin_turn` succeeds, for every turn. `turn` is its number among the chat's turns since the app started (`turns_begun`) |
| `turn-settled` | `{chatId, turn, messages, failure}` | `finish_turn` on a live entry, after `persist_turn`, so fetches read saved data. `messages` is how many messages the record held as it settled, `failure` is the turn's failure, and `ActiveTurns` keeps recent settled record snapshots, the last two of each chat (`SettledTurn::record`), so a view that hears it late reads that turn's own snapshot without mixing a later turn's record |
| `jobs-changed` | `{chatId?}` | every job-store write that changed something |
| `activity-changed` | `{}` | an extraction run changed phase, a deadline request, space check, topic grouping or plugin question started or ended, or a chat's first terminal opened or its last one left (`agent::extraction::extraction_runs`, `services::spaces::deadline_requests`, `services::spaces::space_checks`, `services::graph::topics`, `services::plugins::ask`, `services::turns::terminal_views`) |
| `chats-changed` | `{}` | a lesson was created, renamed, moved to another space or deleted. The lesson list and the space's progress read it |
| `spaces-changed` | `{}` | a space was created, edited, closed or deleted, or its files changed |
| `learner-sent` | `{chatId, from, messages, steer}` | the services took an input of the learner's: a message, an answer or a steer, with who sent it (`from`: `"window"` or a terminal view's number, `SentFrom`) and the messages it added. `steer` is true for a line that went into the running reply, which the record gets as that turn ends. Told after the write-ahead is saved and before `turn-started` (`services::turns::learner_sent::told_sent`); a steer as the live turn takes it (`steer_live_chat`). The terminals print what another sent, and the lesson page reads the record again unless the line is a steer, so words sent from a terminal show before their reply ends |
| `record-changed` | `{chatId}` | a lesson record changed without a turn: a problem discard, an answer to a question from earlier, a kept sentence's part dropped or brought back, an answer that leaves a sibling question open, or a finished compaction. The review calls and `drop_kept_part` also emit it during a turn |
| `agent-action` | action | a new line in activity log (`services::app::agent_actions`, saved in `data/agent-actions.json`) |
| `rules-changed` | `{saved?}` | a teaching rule was saved, undone or edited (`services::app::agent_rules`). `saved` (`{text, where}`) carries a rule the teacher just saved, and the app shows a notice with Undo |
| `agent-notes-changed` | `{}` | the teacher remembered or forgot a note about the learner (`services::workspace::tools::memory`). An open Settings page reads its list of notes again |
| `graph-changed` | `{spaceId}` | a topic grouping was saved, or the learner deleted facts of the space (`services::graph::topics`, `services::graph::graph`). A deletion of many facts sends it once per space. The space's progress reads it |
| `mocks-changed` | `{spaceId}` | one of a space's mocks changed, or a request for one started or ended (`services::mocks`). A saved mock answer is silent |
| `files-added` | `{spaceId, files}` | a linked folder scan added files (`services::spaces::folder`). The app marks them as new |
| `files-removed` | `{spaceId, files}` | files a linked folder no longer holds were dropped with their facts (`services::spaces::folder`), told once for each scan. The app shows a notice |
| `deadline-request-changed` | `{spaceId, deadlineId}` | a deadline request started or ended (`services::spaces::deadline_requests`) |
| `proposals-changed` | `{checkEnded?}` | what waits to be proposed for a space changed: a pending space check, a study file that waits for the learner's decision, or a file's place in the reading queue (`services::spaces::proposals`, `space_checks`, `pipeline::queue`). `checkEnded` is true only when a space check ended, and a refusal shown because of that check goes then |
| `space-checked` | `{run?, spaceId, agent?, lines?, said?, failed?}` | a space check ended (`services::spaces::space_checks`). One that changed something carries `run` for Undo and `lines` for the learner. One that ended well and changed nothing has neither. Both carry `agent` and `said`, the agent's last line or null. One that failed carries only `failed` and the space. The app shows a card for the first and a notice for the others |
| `vault-notes-changed` | `{}` | the notes folder setting changed, or a note godspeed writes there was written, found again, marked removed or began waiting (`services::vault`). The app shows a notice when notes could not be written |
| `teacher-work` | `{}` | the teacher's round of work (an Ask page chat's turn) began, gained a step or ended (`services::turns::turn_work`); the frame reads it with `teacher_work` |
| `lesson-work` | `{chatId}` | a lesson's running turn began, gained a step or a plan, or ended (`services::turns::turn_work`); the lesson's desk reads it with `lesson_work` |
| `agent-health` | `{}` | a check of the picked agent began or ended, or its sign-in started, ended or failed (`services::app::agent_health`, `agent_login`); the setup card reads it with `health_view` |
| `agent-update` | `{state, line, command, link, agent}` | an agent's update started, printed a line (`running`), finished (`done`) or failed (`failed`, with the line that names what went wrong); `command` is what it runs (`services::app::agent_update`), which the setup card offers to copy; `link` is the page of what must be installed first, else null; `agent` is the agent it updates, and the card shows only the picked one's |

### 10.3 Rules for emitters

- Emit after write succeeds, so a fetch triggered by event reads saved data.
- A change that changed nothing (update of a missing id, delete of an absent row) emits nothing.
- Content writers stay silent: `save_messages`, `append_turn_usage`, `append_extraction_usage`, `save_tree`. `save_messages` would fire on every turn save, and list-visible effects already arrive through `turn-started` and `turn-settled`. Tests pin this.
- Reads never emit.

### 10.4 Rules for consumers

- A screen's handler reads the screen's current state, never a copy taken when it subscribed, and ignores an event whose `chatId` is another chat's.
- On `turn-started`, a lesson attaches to the running turn's stream (`attach_turn`, `crates/app/src/pages/lesson_stream.rs`). While attached, the stream's final event settles the turn; `turn-settled` then reads the saved record again.
- A view that prints what it hears in order, as the terminal does, attaches by the turn's number and shows a settled turn as `turn-settled` tells it, never by which turn runs now.
- A record read from the services has one owner in the app (a page or the frame); other views read from it, and an event reads it again once.
- Every subscriber reads once when it starts, so it never waits for an event to show what is already saved.

### 10.5 What still polls

- The notes folder is looked at once a minute by the scanner (`vault::maintain::minute_check`), because files change outside godspeed; the app hears of a change by `vault-notes-changed`.
- A running lesson's wait line sweeps once a second (`SWEEP` in `crates/app/src/kit/lesson/wait.rs`), with no read.
