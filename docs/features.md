# Features

Every feature a learner can use, and the control that reaches it. A feature is finished only when its Home is a control a learner can see before the feature exists. `tests/repo/features.test.ts` fails when a teacher tool is in no row, a row names a tool that is gone, a Home id is made nowhere in the app's code, or a Shown by file is not a layout check. Home holds the gpui id of the control, and Shown by holds the layout check file that draws or presses it.

To add a row:

1. Name the feature in the app's own words, and the page it lives on.
2. Put the gpui id of the control that reaches it in Home, as `crates/app/src` makes it: `ctl:<page>:<thing>` for a key or field, `reg:<name>` for a region. Write `none: <reason>` only when no such control exists.
3. Put the name of the file in `crates/app/src/layout_check/` whose check draws or presses that control in Shown by. A feature only the teacher makes needs one if any check draws it.
4. Put the teacher tools, key actions and pages the feature is the home of in Covers, each in backticks.

| Column | Holds |
|---|---|
| Home | The gpui id of the control a learner can click or see before the feature exists, as `ctl:<page>:<thing>` or `reg:<name>`. A block drawn only after the teacher made the thing is not a home. |
| Shown by | The file name in `crates/app/src/layout_check/` whose check draws or presses the Home control. |
| Made by | `learner` when a control of the app makes the thing, `teacher` when only the teacher's tool call can. |
| Covers | Teacher tools (`crates/services/src/workspace/tools.json`), key actions (`crates/app/src/kit/keymap.rs`) and pages (the `Place` and `SpacePage` values in `crates/app/src/pages/mod.rs`). |

## Features

| Feature | Page | Home | Shown by | Made by | Covers |
|---|---|---|---|---|---|
| Home | Home | `ctl:nav:home` | `reach.rs` | learner |  |
| Featured next deadline and later deadlines | Home | `ctl:home:featured-deadline` | `screens_one_window.rs` | learner |  |
| Unified Home and Space chat composer ("Ask anything", one Send key, opens in place on `Place::SavedLesson`; a chat started on Home has no space, one started on a Space is in that space) | Home; Space | `ctl:study:ask` | `screens_one_window.rs` | learner | `new-session` |
| Start a guided study plan from any chat ("Teach me this" in Ideas or typing a topic in "Ask anything", before the first space too) | Home; Space; Lesson | `ctl:study:ask` | `screens_study.rs` | learner |  |
| Add a space | Top bar, plus list; a new learner's Home | `ctl:nav:add-space` | `screens_space_dialogs.rs` | learner | `create_space` |
| Switch between spaces | Top bar | `ctl:nav:space-<id>` | `reach.rs` | learner |  |
| Days left to a space's nearest deadline, on its tab ("today", "tomorrow", "3 days"; the open tab leaves them out while its page says that deadline in large words, and its name for screen readers still says them) | Top bar | `ctl:nav:space-<id>` | `screens_tab_row.rs` | learner |  |
| Open a space whose tab folded for lack of room ("N more", a row per folded space with its days left) | Top bar | `ctl:nav:more-spaces` | `screens_tab_row.rs` | learner |  |
| Edit a space's name and description | Space tab menu | `ctl:menu:edit-space` | `screens_space_dialogs.rs` | learner | `update_space` |
| A space's signature and icon | Edit space | `ctl:space-dialog:icon-<id>` | `screens_space_dialogs.rs` | learner |  |
| Rules for one space | Edit space; Settings, Teaching | `ctl:settings-teaching:area-space-rules` | `screens_settings_agent.rs` | learner |  |
| Close a space | Edit space | `ctl:space-dialog:close-space` | `screens_space_dialogs.rs` | learner | `update_space` |
| Reopen a closed space | Top bar, plus list | `ctl:menu:reopen-<id>` | `screens_space_dialogs.rs` | learner | `update_space` |
| Delete a space | Space tab menu | `ctl:menu:delete-space` | `screens_popups.rs` | learner |  |
| A space's page (its nearest deadline and its day in large words on the left, ending in an arrow tile that opens it, how ready you are and the teacher's note on one line, a longer note unfolding in place from a chevron tile at the line's end, then up to three more deadlines and "N more"; on the right one panel with the lesson to go on with, the Ask box and Chats and files; one column under 1200 points; a space with no deadline shows its name and the teacher's note or else when it was last worked in, in a lesson or a chat, and an empty space asks what you are working toward) | Space | `ctl:nav:space-<id>` | `screens_one_window.rs` | learner | `SpacePage::Progress` |
| Take a mock for a whole space | A space's chat, Made | `ctl:progress:take-mock` | `screens_one_window.rs` | learner |  |
| Make or open a cheat sheet for a whole space (it opens on its own page) | A space's chat, Made | `ctl:progress:cheat-sheet` | `screens_one_window.rs` | learner |  |
| Open a deadline from the space's page (the nearest one by its words or its arrow tile, a later one, or the "N more" tile to show the rest) | Space | `ctl:progress:nearest` | `space_page_looks.rs` | learner |  |
| Start an empty space with Add a deadline or Add files | Space | `ctl:progress:add-files` | `progress_keys.rs` | learner |  |
| Chats and files sheet (rises over the space's page with Back, its name and Find across its top, its keys a key high and Add files a word tile; it ends above the corner cards; Esc or a press outside closes it; the bar's left key and ⌘B open it too) | Space | `ctl:progress:chats-and-files` | `progress_keys.rs` | learner |  |
| Chats list with "All N chats" (Find in the top bar filters it; each chat is listed once: a Space lists its own chats, Home lists only the chats with no space; the chats of a closed space come back when it is reopened; Search sessions finds them, and opening one reopens its space; an empty rail says "No chats yet.", on Home too) | Space, Chats and files; a space's chat; Home | `ctl:ow-files:all-sessions` | `screens_one_window.rs` | learner | `Place::SavedLesson` |
| Go on with the newest unfinished lesson (the lesson tile on a space's page; Home's Continue) | Space; Home | `ctl:progress:lesson` | `screens_space_dialogs.rs` | learner |  |
| Teacher's note on a space (one quiet line under the large words: under how ready you are when the space has a deadline, else in place of when it was last worked in; cut to one line, with the whole note in its tip) | Space | none: drawn once the teacher wrote a note | `screens_one_window.rs` | teacher | `set_space_note` |
| Path to a goal (its next topic is the lesson tile's lesson) | Space (no folder) | `ctl:progress:lesson` | `screens_space_dialogs.rs` | teacher |  |
| Files list with collapsible groups and Add files (+) | Space, Chats and files; a space's chat | `ctl:ow-files:add` | `screens_one_window.rs` | learner | `add_space_file` |
| File opened beside the page (warm-paper PDF preview, page stepper, Enlarge, Show in Finder and close key; on a space's page in a pane at the window's right when the page is 992 points wide or wider, and on a narrower page a pane that covers the whole page, holds the keys and closes with Esc; beside a chat in the right column's File tab, with the citation hover tether) | Space; Lesson | `reg:ow-file:view` | `screens_one_window_p2.rs`, `space_page_motion.rs` | learner |  |
| Add or link a folder to a folderless space or new learner Home | Top bar; New learner Home | `ctl:head:add-folder` | `screens_one_window.rs` | learner | `link_space_folder` |
| Quick File Tree drawer (browse, copy paths and mention files from any page; on a space's page the same key opens Chats and files) | Top bar | `ctl:head:file-tree` | `screens_files.rs` | learner | `toggle-file-tree` |
| Show or hide right column | Top bar | `ctl:head:right-col` | `screens_one_window.rs` | learner | `toggle-right-column` |
| Right column Plan, File and Deadlines switcher | Home; Lesson | `reg:ow-right:switcher` | `screens_chat_first_shots.rs` | learner |  |
| End plan | Lesson | `ctl:lesson:end-plan` | `screens_chat_first_shots.rs` | learner |  |
| Sync files across all spaces (pick spaces and files to keep searchable at 0 tokens or build facts, retry timed-out reads, rescan linked folders, or add, snooze or mute manual spaces) | Space tab menu | `ctl:menu:sync-space-files` | `screens_sync.rs` | learner |  |
| Local topic and related-file links (linked searchable files with Build facts in Graph topic panels) | Graph | `ctl:graph:topic-build-facts` | `screens_graph.rs` | learner |  |
| Find a file by name | Space | `ctl:head:find` | `screens_one_window.rs` | learner |  |
| A "new" badge on newly scanned files in the Files column | Space | `ctl:head:file-tree` | `screens_one_window.rs` | learner |  |
| Graph | Top bar; Graph | `ctl:head:space-graph` | `reach.rs` | learner | `SpacePage::Graph`, `Place::Graph`, `jump-graph` |
| Find on the Graph | Graph | `ctl:head:find` | `screens_graph.rs` | learner |  |
| Topic and fact panels | Graph | `reg:scroll:graph:topic-pane` | `screens_graph.rs` | learner |  |
| All facts (every fact once, under the chat or file it was born in, with search and sorts) | Graph | `ctl:graph:all-facts` | `screens_graph_facts.rs` | learner |  |
| All spaces (the Graph widened to every open space, with the facts in no space as Unsorted last, and back) | Graph | `ctl:graph:all-spaces` | `screens_graph_spaces.rs` | learner |  |
| Delete facts (a press picks only that fact; the question names every fact) | Graph, All facts; Graph, a fact's panel | `ctl:graph:picked-delete` | `screens_graph_facts.rs` | learner |  |
| Import notes | Graph | `ctl:graph:import-notes` | `screens_graph.rs` | learner | `import_notes` |
| Graph zoom and pan (scroll, pinch, drag, +, - and 0 keys, and −, %, + controls in the foot bar) | Graph | `ctl:graph:zoom-in` | `screens_graph.rs` | learner |  |
| Arrange topics on the Graph | Graph | none: drag a topic cluster in far view (not in All spaces); Reset layout appears in the foot bar once moved |  | learner |  |
| A diagram close up: Enlarge opens it fitted, a drag pans, a scroll or pinch zooms about the pointer, and Zoom out, Fit and Zoom in sit along its foot | Lesson | `ctl:reading:mermaid-expand-<key>` | `screens_diagrams.rs` | learner |  |
| A figure close up, the same way: Enlarge above the figure the teacher drew | Lesson | `ctl:lesson:visual-<n>-open` | `screens_pan_zoom.rs` | learner |  |
| The plan map: a branching plan's unfolded step row carries a small map, and a click opens The plan, every step boxed with the current one lit, which pans and zooms the same way | Lesson | `ctl:lesson:plan-map-open` | `lesson_keys.rs` | learner |  |
| The cheat sheet canvas: every kept version's pages on a dotted plane, newest on the left, a drag or scroll pans, a pinch or Ctrl and a scroll zooms, and −, the percent, +, Fit and Point at the sheet below | Cheat sheet | `ctl:cheat-sheet:zoom-fit` | `screens_sheet_canvas.rs` | learner |  |
| Deadlines | Space; Home | `ctl:progress:add-deadline` | `reach.rs` | learner |  |
| Add a deadline | Home; Space | `ctl:home:add-deadline` | `screens_deadlines.rs` | learner | `add_space_deadline` |
| A card when a space looks to be missing a deadline | Home; corner on the space's page and its plugin tabs | `reg:home:teacher-gap` | `screens_one_window.rs` | learner |  |
| A card that offers a check of a space, with its reasons: Run check has the teacher check it, Skip drops the offer, and a check that changed something shows what changed with Undo | The corner of every page that shows corner cards | `ctl:space-notice:run` | `screens_space_dialogs.rs` | learner |  |
| A deadline's page | Deadline | `ctl:progress:deadline-<id>` | `screens_deadlines.rs` | learner | `Place::Deadline` |
| Edit a deadline | Deadline | `ctl:head:edit-deadline` | `screens_deadlines.rs` | learner | `update_space_deadline` |
| Mark a deadline done | Deadline | `ctl:deadline:done` | `screens_deadlines.rs` | learner |  |
| Remove a deadline | Edit deadline | `ctl:deadline-dialog:remove` | `screens_deadlines.rs` | learner | `remove_space_deadline` |
| What a deadline covers and leaves out | Deadline | `ctl:deadline:covers-pick` | `screens_deadlines.rs` | learner |  |
| Ask the teacher to check what a deadline covers | Deadline | `ctl:deadline:covers-ask` | `screens_deadlines.rs` | learner |  |
| Study for a deadline | Deadline | `ctl:deadline:study` | `screens_deadlines.rs` | learner |  |
| Homework problems | Deadline, a lesson | `ctl:deadline:work` | `screens_deadlines.rs` | learner |  |
| Study guide for an interview | Deadline | `ctl:deadline:ask-guide` |  | teacher |  |
| What it's like file | Deadline | none: drawn only after the teacher linked the file |  | teacher |  |
| Mock exams (for a deadline or a whole space) | Deadline; Space Made; a mock | `ctl:deadline:mock-take` | `screens_deadlines.rs` | learner | `Place::Mock` |
| Make a cheat sheet | Cheat sheet | `reg:cheat-sheet:empty` | `screens_cheat_sheet.rs` | teacher |  |
| Open a cheat sheet (for a deadline or a whole space) | Deadline; Space Made; a lesson | `ctl:deadline:cheat-sheet` | `screens_one_window_p2.rs` | learner | `Place::CheatSheet` |
| Cheat sheet beside a lesson | Lesson | `reg:lesson:sheet-panel` | `screens_lesson_panels.rs` | learner |  |
| Write to the teacher in a lesson, in the writing row at the lesson sheet's foot: a question, or while it writes, what to focus on, with Stop at the row's end | Lesson | `ctl:lesson:writing` | `lesson_keys.rs` | learner |  |
| A lesson's model and effort, in the writing row | Lesson | `ctl:lesson:model` | `lesson_keys.rs` | learner |  |
| The desk: while the teacher works on a reply, in the lesson text with no box, one sentence on what it does, its steps (its own web searches and file reads too) and the page of the file it reads as a sheet of paper, with no paper of its own while the open problem's sheet is on the page; its steps stay until the reply is finished, and in a wide window the page lies under the words at the left while the steps rest on the writing row at the right | Lesson | `reg:lesson:desk-paper` | `screens_live_lesson.rs` | learner |  |
| The teacher's reply, written into the chat or lesson as it comes | Lesson | `ctl:lesson:next` | `screens_approvals.rs` | learner |  |
| Allow, Deny or steer what the teacher wants to run (a command, a file change, a web page, or a proposed workspace plan), on a card on the desk, or under a cheat sheet's working line while the teacher works on it | Lesson; Cheat sheet | `ctl:lesson:allow` | `lesson_keys.rs` | teacher | `propose_plan` |
| Stuck keys, over the writing row while a question or problem waits | Lesson | `ctl:lesson:hint` | `lesson_keys.rs` | learner |  |
| How a problem ended: under the learner's answer, the outcome and the teacher's verdict, with Show solution folding out the model solution; a discarded problem leaves one line | Lesson | none: drawn only after the teacher concluded a problem | `screens_lesson_close.rs` | teacher |  |
| As printed: a problem shown as its PDF page turns into the page's own white paper, in the problem card's head, with Enlarge beside it to fill the window with the page | Lesson | `ctl:lesson:piece-printed` | `screens_lesson_layout.rs` | learner |  |
| Whole problem: in a room under 1000 points wide a long problem is a strip over the lesson sheet folded to a few still lines of the part the learner is on, and one key in its head opens it and folds it again | Lesson | `ctl:lesson:turn-whole` | `screens_lesson_layout.rs` | learner |  |
| A figure the teacher draws under its reply, or under a problem's text in the problem card while the learner works on it, in the theme's colors ("Draw it" in the writing row's Ideas asks for one) | Lesson | `ctl:lesson:ideas` | `lesson_keys.rs` | teacher |  |
| Answer a question with the keyboard | Lesson | `ctl:lesson:choice-<n>` | `screens_questions.rs` | learner | `question-focus`, `question-next-row`, `question-prev-row`, `question-pick-row`, `question-submit`, `question-pick-number` |
| Rename a chat or lesson (middle chat header when wide, top-bar crumb below 960 pt) | Lesson | `ctl:head:title` | `screens_lesson_panels.rs` | learner | `rename-session` |
| Session menu (`reg:menu:lesson-more`): discard the open problem, export, move, stats, delete (skip sits directly on the in-stream check card) | Lesson | `ctl:head:more` | `screens_lesson_panels.rs` | learner |  |
| Find in a lesson | Lesson | `ctl:head:find` | `lesson_keys.rs` | learner | `find` |
| Document panel (narrow chat overlay; wide chats open PDFs in the right-column File tab) | Lesson | `ctl:head:document` | `screens_lesson_panels.rs` | learner |  |
| Attach pictures or PDFs (the `+` first among the writing row's keys) | Lesson; Home; Space | `ctl:lesson:attach` | `screens_questions.rs` | learner |  |
| Your thinking in a lesson | Lesson | none: ⌘T shows or hides all of it; a single row's own key shows only on that row | `screens_questions.rs` | learner | `toggle-user-thinking` |
| Search sessions (chats and lessons, all opening on `Place::SavedLesson`) | Menu | `ctl:menu:search-sessions` | `screens_popups.rs` | learner | `sessions-search` |
| Calculator | Any writing box | `ctl:menu:keyboard-shortcuts` | `shortcuts.rs` | learner | `calculator-keep` |
| A plugin's lesson word and space tab | Lesson, space tabs | `ctl:settings-plugins:add-tab` | `screens_settings_agent.rs` | learner | `Place::Plugin` |
| Teacher's strip, which opens and closes the teacher's panel and says when the teacher needs you | Right edge | `ctl:nav:teacher` | `reach.rs` | learner |  |
| Chat with the teacher on `LessonPage` inside the Space or Home workspace: in-stream check cards (Answer, Skip, Stuck?), always-chat foot composer, steps and Allow cards on the desk, Stop by Send | Home; Space; Lesson | `ctl:study:ask` | `screens_ask.rs` | learner |  |
| A session's model and effort in the overview composer | Home; Space | `ctl:study:model` | `screens_ask.rs` | learner |  |
| Inline Quick check for due spaced-repetition questions (on a space's page, a row under the Ask box while questions are due) | Home; Space | `ctl:progress:quick-check` | `screens_study.rs` | learner |  |
| The teacher's panel: Activity on every page (with Waiting for you at the top for locally detected file and space updates), with the teacher's name or Working and the Follow key above it, never a chat or a box | Teacher's panel, opened from the strip | `reg:activity:list` | `screens_activity.rs` | learner |  |
| You asked: the lines a page key handed the teacher, each with its steps while it works, a Stop, and Answer or Read once it needs you or has replied | Teacher's panel, Activity | `reg:activity:asked` | `screens_activity.rs` | learner |  |
| Follow: while the panel is shut, Follow's slip at the page's foot saying what the teacher does and listing its steps (whether Follow is on or off), with inline Follow, Back, Stop and Read controls, full-border highlights cleared on click/focus, grouped multi-deadline visits, clickable Recent rows in Activity, and Follow holding automatic moves on lessons, mocks and cheat sheets | Teacher's panel; the slip on every page but a lesson, a mock and a cheat sheet | `ctl:activity:follow` | `screens_activity.rs` | learner | `open_page` |
| Activity and graph costs | Teacher's panel, Activity | `reg:activity:costs` | `screens_activity.rs` | learner |  |
| Saved rules | Settings, Teaching | `ctl:settings-teaching:area-<id>` | `screens_settings_agent.rs` | learner | `save_rule` |
| Delete a remembered note | Settings, Teaching | `ctl:settings-teaching:area-remembered` | `screens_settings_agent.rs` | learner | `forget` |
| Notes in Obsidian or a notes folder | Settings, General; Progress; lesson end; Graph | `ctl:settings:vault-other` | `screens_settings.rs` | teacher | `write_vault_note`, `search_vault` |
| Add a remembered note | Settings, Teaching | none: only the teacher adds one; you can only delete | `screens_settings_agent.rs` | teacher | `remember` |
| Settings | Menu | `ctl:menu:settings` | `reach.rs` | learner | `Place::Settings`, `open-settings` |
| Pick the teacher's agent, and see whether it can teach | Settings, Teacher; onboarding | `reg:agent:card` | `screens_settings_agent.rs` | learner |  |
| While the agent can't run, the overview composer shows why above its writing row, with the key that fixes it and the other agent | Home; Space | `reg:study:setup-foot` | `screens_ask.rs` | learner |  |
| Log in to the agent | Settings, Teacher, and the card wherever it shows | `ctl:agent:account-key-0` | `screens_settings_agent.rs` | learner |  |
| Update the agent | Settings, Teacher, and the card wherever it shows | `ctl:agent:version-key-0` | `screens_settings_agent.rs` | learner |  |
| Teacher name | Settings, Teacher | `ctl:settings-teacher:name` | `screens_settings_agent.rs` | learner |  |
| Sounds | Settings, General | `ctl:settings:sounds` | `screens_settings.rs` | learner |  |
| Noise: soft brown noise to study to, on and off with one word, hidden while Sounds is off | Top bar | `ctl:nav:noise` | `screens_sound.rs` | learner |  |
| Deadline reminders | Settings, General | `ctl:settings:deadline-reminders` | `screens_settings.rs` | learner |  |
| Menu bar countdown | Settings, General | `ctl:settings:menu-bar-countdown` | `screens_settings.rs` | learner |  |
| Updates | Settings, General | `ctl:settings:update-check` | `screens_settings.rs` | learner |  |
| Release notes | Settings, General | `ctl:settings:release-notes` | `screens_settings.rs` | learner |  |
| Report a bug | Settings, General, Mac Help menu | `ctl:settings:report-bug` | `screens_settings.rs` | learner |  |
| Background: Fog, See-through (Mac only), Your picture or Plain color, under a dark layer from 3 to 60% | Settings, Appearance | `ctl:settings:bg-fog` | `screens_appearance.rs` | learner |  |
| Your picture as the background, chosen, changed or removed | Settings, Appearance | `ctl:settings:bg-picture` | `screens_appearance.rs` | learner |  |
| A space's own color: any hue and strength, or one of the eight. With a free color, the space's small details (menu squares, meters, check boxes) use the nearest of the eight. | Space tab menu, Color | `ctl:menu:space-color` | `screens_appearance.rs` | learner |  |
| Reading font | Settings, Appearance | `ctl:settings:font-trigger` | `screens_settings.rs` | learner |  |
| Text size | Settings, Appearance | `reg:settings:text-size-slider` | `screens_settings.rs` | learner |  |
| Teaching areas and switches | Settings, Teaching | `ctl:settings-teaching:area-<id>` | `screens_settings_agent.rs` | learner |  |
| Quiz style | Settings, Teaching | `ctl:settings-teaching:quiz-mc` | `screens_settings_agent.rs` | learner |  |
| Edit full instructions | Settings, Teaching | `ctl:settings-teaching:edit-instructions` | `screens_settings_agent.rs` | learner |  |
| Web search key | Settings, Teaching | `ctl:settings-teaching:tavily-save` | `screens_settings_agent.rs` | learner |  |
| Teacher folder and start command | Settings, Teacher | `ctl:settings-teacher:change-folder` | `screens_settings_agent.rs` | learner |  |
| Agent's own skills, plugins and MCP servers | Settings, Teacher | `ctl:settings-teacher:own-tools` | `screens_settings_agent.rs` | learner |  |
| Terminal command (`godspeed chat`, a folder's chat in the code editor's terminal, and `godspeed chat new` for another chat in that folder; there `/test` runs a coding problem's test, and then each save of the file does) | Settings, Teacher | `ctl:settings-teacher:install-terminal` | `screens_settings_agent.rs` | learner |  |
| Onboarding | First launch | `ctl:onboarding:start` | `screens_first_run.rs` | learner |  |
| Page magnifier | Any page | `ctl:menu:keyboard-shortcuts` | `shortcuts.rs` | learner | `page-magnify` |
| Keyboard shortcuts list | Menu | `ctl:menu:keyboard-shortcuts` | `shortcuts.rs` | learner | `shortcuts` |
| Back and Forward | Mac Go menu | none: the Mac menu and ⌘[ and ⌘] only | `reach.rs` | learner |  |
| Open godspeed Folder | Menu; Mac File menu | `ctl:menu:open-godspeed-folder` | `screens_popups.rs` | learner |  |
| A page that is gone | Any address | `ctl:page:go-home` | `screens.rs` | learner | `Place::Gone` |
| The agent's own tools | None | none: not a learner feature |  | teacher | `list_lessons`, `read_lesson`, `list_spaces`, `read_space`, `read_passage`, `search_graph`, `search_space_files`, `set_space_file_kind`, `unlink_space_folder` |

## Upgrade code

Code that only upgrades older installs. Remove it when its last row no longer applies.

| Code | What it does | Goes when |
|---|---|---|
| `crates/services/src/app/old_talk.rs` | Exports the old Talk chat once, as `Talk.md` in the godspeed folder. | Nobody updates from 0.6.6 or older. |
| `crates/services/src/app/old_setup.rs` and `crates/app/src/kit/old_setup_notice.rs` | Remove the old Claude Code plugin and the Codex server block, and show the corner card that offers to remove them. | Nobody updates from before 0.5.8. |
| `crates/core/src/spaces/prep_upgrade.rs` | Turns a space saved as a prep into a normal space with a study guide, an interview deadline and its mocks. | Nobody updates from 0.6.5 or older. |
