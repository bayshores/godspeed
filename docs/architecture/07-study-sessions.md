## 7. Study sessions

Every new chat and study session is one unified record kind: `ChatKind::Chat`, saved as `kind: "study"` on disk (legacy `"talk"` records also map to `ChatKind::Chat`). No prober runs, and every turn uses the same unified `chat_setup` pipeline (`agent::teacher::teacher_agent::chat_setup`) with both workspace tools and teaching tools.

Started from:

- The unified 1-button `"Ask anything"` composer in a space's panel (`crates/app/src/kit/one_window/middle_sheet.rs`): press **Send** (or Enter) to create a chat (`create_chat`) in that space, which opens in place on `LessonPage` inside the space's workspace, with optional attachments or picked graph facts. The services refuse a new chat or lesson with no space (`NEEDS_A_SPACE`). Asking the teacher to teach a topic, or picking **"Teach me"** in a chat's Ideas outside a running plan, starts a study plan inside the same chat via `plan_init`; on the running plan's current step, "Teach me" goes on inside that plan
- The sidebar of a space; the chats from before every chat had a space are listed under Unsorted chats (the Menu, under an empty space's Ask box while it is the only open space, and Search), where one opens read-only and "Move to a space" carries it into a space to go on
- The lesson tile on a space's page, or Study on a deadline page
- Study in a topic's or a fact's panel on the Graph tab, or Study on a Space page
- "Go over it with {teacher}" on a mock's results
- Study on a space's path (§6.3)
- Study from a file opened beside a space's page or in the right-column `File` tab beside a chat (a lesson on files, [7.2](07.2-lessons-on-files-and-homework.md))

Older `teach` and `practice` lessons on disk keep working with their own agents. Practice lessons are never extracted into the graph. Plain `ChatKind::Chat` sessions skip graph extraction until a plan exists or a `quiz` or `explain` check is posed (`extracts_facts`).

### How a session starts

`create_lesson` (`services::turns::lessons`) makes the opening markers and the plan first and saves the chat once with all of it (`create_opened_chat`), so a start that fails leaves no chat. A homework session and a plain chat are born the same way.

1. Picked facts become a `graph-context` marker through `chains_for_selection` (`core::graph::chains`). A chain is included when its conclusion and every premise are picked; a picked fact in no included chain stands alone.
2. Picks are grouped into topics in space order (`core::study::study`). Each topic has its material when it has one, and learner's standing: untested, weak, shaky or strong, with "(latest wrong)" on a weak topic whose latest answer was wrong.
3. These go into a `study-context` marker. The move for each material and standing pair is a table in `crates/agent/prompts/study/10-study.md`, so a prompt override can change it.
4. App saves matching plan tree, so plan row lists topics from start.

A typed subject, a deadline with no space topics for it, or a picked fact that is in no topic yet starts differently. A lesson on such a fact is named after it ("Study: Bayes' rule").

1. The `study-context` marker holds the no-topics note (`no_topics_text`) instead of a topic list. It tells the agent to write 1 to 2 opening sentences to the learner first before any tool call, then use `search_graph` if needed (where a fact with `asked: never` is not held), call `plan_init` silently with a plan of at most 8 nodes in that same reply, and start the first node. For a typed subject in a space with no picked facts, the note ends with the nearest space topics and where the learner stands on each (`LessonStart::typed`, `nearest_topics_for`): the topics of the best 8 fact-search hits for the subject, 3 at most. A deadline with no topics and a picked fact get no such lines. When the search cannot run, the lesson starts without them and the error is logged.
2. The app saves no tree, so the plan row stays hidden until that `plan_init` call.
3. The agent calls `plan_init` again, with the same slugs for nodes already worked on, when answers show the map is wrong or the learner asks for a change.
4. The note tells the agent to leave `review` out of `topic_done`, since questions from earlier come only from space topics.

Lessons on files, the Document panel and homework sessions are in [7.2](07.2-lessons-on-files-and-homework.md).

### Unfinished lessons

Each lesson row in the progress read carries `step` (`{ done, total }`, the steps the lesson's step bar ticks, only when the lesson has a plan: a visited step, and the current one while the lesson waits at its topic's stop or ended there, `steps_done_lh`), `problems` (`{ done, total }` of a homework lesson's deadline's list or a lesson on files' first file's, only when one is listed; its blocks show instead of the steps), `unfinished` (set only when true), on an unfinished row where its plan stopped (`stop`: `{ at, next }` while it waits at a stop, else `inTopic`: the topic it is in the middle of, `insert_stopping_place`) and `deadlineId` (the deadline it was started from). The app decides `unfinished` (`derive_progress::lesson_rows`, with `lesson_finished` from `core::study::continue_study`), and Progress reads it (the unfinished lessons in its Continue card; the finished ones in its Lessons sheet, never both). Each of a deadline's lessons is unfinished on its own. A lesson is unfinished when:

1. It is a homework lesson, it is its deadline's latest homework lesson, the deadline is not done and not every problem is done. A deadline with no problems posted counts as not every problem done.
2. It is a lesson on files with problems listed, and one is not done.
3. It has a plan that has not reached its end, is not ended by a `plan-ended` marker (`plan["ended"]`), and either is not at its last step in learning order or has a stop left to go on from.
4. It is a non-chat legacy lesson (`teach` or `practice`) with no plan and a waiting question, open problem, or zero answers. A planless `ChatKind::Chat` session is unfinished only while a question or open problem is waiting; plain chats without a plan or waiting work are not unfinished.

### The Continue hero

The top action row of the One Window middle sheet (`crates/app/src/kit/one_window/middle_sheet.rs`) on a space's page.

| Part | Rule |
|---|---|
| Top lesson | The unfinished one last worked in: its title (a link) across the card's width, when it was left and where it stopped (`leftWhen`: "2 hours ago, in the middle of Free list"), its blocks with their count, then More and the key Continue, or Work on it for homework. |
| Rows under it | The older unfinished lessons, newest first, up to three lessons in all until "Show all N". A deadline's Lessons card draws its rows with the same list (`LessonList`) |
| Bright keys | On Progress the card's key is the column's only one: the next deadline's keys and the path's key are then plain, and a deadline key that would open the same lesson is left out. |
| Motion | It is at rest when the page loads. It folds open with the first unfinished lesson and folds away with the last. Another lesson at the top redraws that block, and rows slide to a new order. Reduced motion changes it at once |

### The chat and study agent

`chat_setup` (`agent::teacher::teacher_agent`) composes `system-prompt.md`, `prompts/chat/*`, `prompts/teacher/*` (without `teacher/10-planning.md`), `prompts/practice/20-hints.md`, `prompts/study/10-study.md` (plus `prompts/study/20-files.md` for `AgentKind::ChatFiles`), and `prompts/shared/*` (without `shared/14-deadline-changes.md`). Every `ChatKind::Chat` session receives the full set of workspace tools (`workspace_fn_tools` in `crates/services/src/workspace/tools.rs`: spaces, deadlines, files, `set_space_note`, graph search, memory, vault when configured, `open_page`, `propose_plan`), plus `plan_init` and the teaching tools (`chat_tools` in `agent::tools::lesson`):

- `quiz` (`chat_quiz_tool`): available in both plain chats and planned sessions; `nodeId` and plan-order checks run only while `plan_running_now` is true (including right after a same-turn `plan_init`).
- `explain` (`chat_explain_tool`, when free recall is enabled) and `write_code` (`chat_write_code_tool`): refuse with an invalid-input result when no plan is running. Both need the `nodeId` of the plan step they ask; `write_code` has no `type`.
- `problem` and `conclude` (`agent::tools::practice`): `problem` refuses when no plan is running and the session has no file problem list. `conclude` ends the problem's topic only while a plan runs.
- `topic_done`: refuses when no plan is running so it never ends a plain-chat turn; while a plan runs, it accepts any finished topic whose `topic_done` is not stored (`core::study::topic_end::finished_topics`).

Topics go in plan order while a plan runs. A `quiz`, `explain`, `write_code` or `problem` that is the first call on its node is refused when an earlier node in learning order (`ordered_plan_ids`, `core::session::plan_tree`: prerequisites first, then authored order) has no tagged call in the lesson that the tool took (`skipped_node`, `core::session::plan_step_bar`; a shown opener's question counts). The refusal reads `nodeId "<this>": "<earlier>" comes first and nothing in this lesson asked it. Ask it first. His answers in this lesson justify skipping it: send the same call again.` It is sent once a node: the turn's question and problem share one check (`PlanOrder`, `agent::tools::questions`), so the same call sent again goes through, and once a call on that node that the tool took is in the record it never blocks again. A refused call never counts as asked.

A lesson never waits for a click to go on. After a `conclude` the teacher goes on in the same reply (the conclude result says so, `conclude_ack_text`, `core::contracts::chat`). The one pause: after a problem given up, whose shown solution the learner reads first, or discarded, which shows no verdict and no solution (`DISCARDED_ACK_TEXT` tells the teacher so), the foot shows the go-ahead (`go_ahead`, `crates/app/src/derive/lesson.rs`: "Continue" in a plan lesson, "Next problem" in practice; `waits_after_give_up`, `core::session::practice_outcomes`). A lesson with a problem list shows none: its rows open the next problem. A topic's end is a stop: `topic_done` must carry the next topic's opener while a plan topic is still open (`topic_left_after`), and the opener shows at once under an "Up next: <title>" card (`Block::UpNext`, `crates/app/src/kit/lesson/up_next.rs`), which rises in when it arrives. The learner's next input (an answer, a skip, any message; never Try again) saves the UI-only `keep-going` marker first (`pass_stop`, `core::study::topic_end`, in `write_ahead`), so a sitting is still counted and a later day's return carries the `[Resumed]` line. At the plan's last topic the foot says "That was the last topic." with no key. A stop made by a long problem in an older record is passed over on read. Confirming **"End plan"** from the Lesson More menu (`ctl:menu:lesson-end-plan` -> `LessonDialogKind::EndPlan`) calls `end_chat_plan`, which dismisses any pending check or opener and appends a model-visible `plan-ended` marker silently without waking the teacher, clearing `plan_running`, folding out the `Plan` tab, showing a 6-second floating Undo notice (`undo_end_chat_plan` pops those exact appended tail messages when nothing landed since, or falls back to `resume_chat_plan`; the notice holds the answer the learner had begun to the question the end closed, and puts it back under that question, also when they press Undo from another chat), and drawing an inline `"Study plan ended"` card (`ctl:lesson:resume-plan`) in the timeline. Clicking **Resume plan** calls `resume_chat_plan`, which pops a trailing `plan-ended` marker when no messages landed after it or appends a model-visible `plan-resumed` marker with the restored step hint while keeping any open free-chat quiz intact and answerable (`to_llm_messages` defers `plan-resumed` right after the matching `toolResult`). While the teacher writes with nothing waiting, answered checks fold immediately into their 44 pt `Block::Answered` row in the reading column. A first reply stopped before the teacher wrote anything shows `"Start again"` (`continue` input). When the next state changes, the old contents fade out (110 ms) and the new rise in while the foot composer stays still; with reduced motion they swap at once.

A posed problem ends the turn. `practice-next` and `problem-dismissed` mark moving on or skipping. The lesson text draws nothing for `practice-next`: its row is an empty mark, and the page rests the reply at it. In homework and a lesson on files, a `practice-next` with a `number` is a pick from the problem list. Lessons from 0.6.74 may hold `teach-me` markers; they still count as the learner's input and read as his line "Teach me this". A study session is extracted into the graph. A problem solved with hints counts as an answer worth 0.6 of a right one (`HINTED_WEIGHT`), so alone it reads shaky, and counts print it apart: "1 of 2 right, 1 solved with hints". A written answer the teacher grades partly right has the same worth and prints as "1 partly right". An answer whose facts are in no topic (none extracted yet, or new ones still in Ungrouped) counts once for its question's `nodeId` when that is one of the space's topics (`core::study::derive_progress`), so a topic studied today is not untested while its facts are being saved.

### Questions from earlier

godspeed asks some earlier topics again by itself; the app grades them, so no agent is woken. Schedule: `core::study::review`.

| Rule | Value |
|---|---|
| Rest after a right answer | 2, 4, 8, 16, 32, then 64 days |
| After a miss | back within 4 days |
| Deadline covering topic | rest shortened to a third of days left, never under 2 |
| Per space | max 3 a local day |
| Never asked | one shown in last 7 days, the one missed last time, one skipped this sitting |

A question is a stored `topic_done.review`, or a Study `quiz` with `standalone: true` and no `keep` that the learner answered right. A path topic and the Graph topic of its name share one schedule. When a regrouping of the space's facts merges a Graph topic away or gives it a new id, or its lesson moves to another space, its questions come back under the topic that now has most of the facts its answers count for (`services::graph::progress::regrouped_topics`); one whose answers have no facts there is not asked.

They show in a `ChatKind::Chat` session of a space when `review_window_open` holds (`core::study::review`): while a plan runs, during a sitting's first wait with no question, problem, opener or stop open; in a plain chat with no plan, while idle after the first non-cut assistant reply when no review has been answered yet. In a plain chat, skipping once closes the review window for that sitting (`services::turns::review`), and sending a chat message dismisses any open idle review card (`dismiss_idle_review`) as plain `ChatInput::Text` without `About::Review`. The two help rows of `Stuck?` are the exception: they ask about the card, which stays open.

An answer is a UI-only `review` marker: `{of: {chatId, messageId, toolCallId}, nodeId, topic, quiz, answer, sitting, kept?, quickCheck?}`. The answered card stays in the lesson where it was answered, also when the chat is opened again; `quickCheck` marks an answer given on a Quick check outside the lesson, which shows no card in it. An open card stays in front of a question the teacher asks, with what the learner picked, and that question shows once the card is answered or skipped. The learner's next input carries one hidden `[From earlier]` line for the answers since the last one. Progress counts each answer for the quiz it came from.

While a plan runs, or from the two help rows of `Stuck?` in any chat, asking the teacher about an open review card sends `text` with `about: {reviewOf: {chatId, toolCallId}, picked?: [label]}`. A note before the message carries the question, its details, options, pick and explanation, and the question stays open. While the teacher's own question waits behind it, the message is written as a side question.

### Kept sentences

A multiple-choice Study `quiz` may carry `keep: {text (160), source?, fits? (120), stops? (120, required with fits), phrase? (60)}`: one sentence the learner keeps on a right answer, with optional analogy lines and a memory phrase. A keep never refuses its quiz: a keep that breaks the rules is left out of what the checks read, and the stored call keeps it as sent.

When a Study turn is saved (`save_turn`), each new keep gets a UI-only `keep-check` marker from `core::study::kept::keep_verdicts`: `{quizCallId, keep: "shown" | "dropped", fits, phrase, source?: "ok" | "dropped", sourceMark?, note?}`. A keep is not shown when:

- its quiz is a prediction, or its fields break rules
- its reply carries another keep it stores
- topic's previous reply carries a kept sentence learner saw
- topic already kept 2 learner answered right

Analogy lines show on one keep per topic. A keep's `source` must be one mark pointing at a passage, checked like a reply's marks. `note` reaches the teacher in the hidden note after the learner's answer to that quiz.

The lesson page turns right-answered quizzes with a `shown` verdict into `KeptItem` entries shown inside the separate hug-content `Kept` card beneath `Plan` in the right column (`right_kept_card` in `crates/app/src/kit/one_window/right_plan.rs`, derived by `core::study::kept`, replaying `crates/core/tests/golden/kept.json`). Each entry shows its phrase, its sentence, its analogy's `fits` and `stops` lines (when the verdict shows them and no drop marker took them away) and its `source` as `Lecture 6.pdf, p. 14`. The `Kept` card is hidden completely when empty.

- Dropping analogy or phrase writes a UI-only `analogy-drop` or `phrase-drop` marker (`{of, back?, at}`).
- Learner's next input carries one `[Analogy dropped] Regularization: "The leash fits one part"` line per analogy dropped since last such line. Dropping a phrase tells teacher nothing.
- An answered question from earlier carries in `kept` topic's longest-ago shown kept sentence: `{of, text, source?, phrase?}`, never analogy lines.
- Coverage counts `keep.text` as teaching when keep's fields hold.

### Lesson calls that write without a turn

Allowed while a turn runs; never refused for a running turn.

| Call | Input | Answer |
|---|---|---|
| `drop_kept_part` (`services::turns::lesson_events`) | `{of, part: "analogy" \| "phrase", back?: true}` | done. An error for a bad input or a quiz with no kept sentence learner saw with that part |
| `next_review` (`services::turns::review`) | none | `{question: {of, nodeId, topic, quiz}}` or `{question: null}` |
| `answer_review` | `of: {chatId, toolCallId}`, `answer` | done |
| `skip_review` | `of` | done, storing nothing |

The review calls (`services::turns::review`) refuse a bad input:

- `next` returns open question, so asking again gives same one. A question learner asked teacher about this sitting comes first until answered or skipped. The lesson page asks once when a lesson opens, then when a wait begins and when a turn starts or ends.
- `answer` takes the page's graded quiz answer (`{kind: "quiz", correct, answers, confidence?, thinking?}` or `{kind: "quiz", dontKnow: true, answers: []}`), stamped `answeredAt` with the app clock.
- An `answer` or `skip` whose `of` is none of sitting's current picks is refused with `That question from earlier is not open`; the page then gives learner's words back and says question is no longer due.
- Any other bad answer is refused with `An answer is a graded quiz answer with a pick, or I don't know`.
- A skipped question is passed by until sitting ends: the first `next` or `skip` after a gap of 30 minutes or more since that skip forgets it. An `answer`, a `skip` or a question to the teacher is checked before that, so the question on screen stays open.

### All facts

All facts (`crates/app/src/kit/graph/all_facts.rs`, grouping in `crates/app/src/derive/all_facts.rs`) is a sheet over the Graph that lists every fact once, under the chat or notes file it was born in, with the chains it concludes as one line, a search and three sorts.

- A fact's mark picks that fact alone; a group's mark picks the facts born there and none it only names. A fact that a picked fact builds on says so and stays unpicked.
- Delete asks in the sheet's foot and names every fact, then deletes one at a time and stops at the first failure (`delete_graph_nodes`, `crates/services/src/graph/graph.rs`); the page reads the graph again. The fact panel's Delete asks the same question in the panel's foot. Each question belongs to where it was asked (`AskedFrom` in `crates/app/src/pages/graph.rs`), and no new question is asked while the question of a running delete is open, so its answer lands on its own question. Leaving the Graph drops the question, and a delete that fails after that says so in a notice.
