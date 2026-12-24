## 6. The knowledge graph

The extraction pipeline is the only writer of facts and chains: nothing else appends to a graph's `nodes.jsonl` or `chains.jsonl`. Two other writes exist:

- Deletion (`core::graph::graph_deletion`) rewrites ledgers when learner deletes a fact, deletes or moves a lesson, or removes or rebuilds a space file. A fact stays while another chat or file taught it, or a chain that a read shows and another source states names it.
- Topic grouper appends to `topics.jsonl`.

A graph folder holds `nodes.jsonl`, `chains.jsonl`, `sessions.jsonl` (run checkpoints), `coverage.jsonl`, `topics.jsonl`, `sources.json`, `format.json`.

### One extraction run

1. After a turn, `trigger_extraction` (`services::turns::turn_service`) compares lesson with its coverage ledger (`coverage_of`). It starts a run when uncovered tokens reach 4096 (`graph.extractionChunkTokens` in `factory_settings`, not a setting). One run per source in flight.
2. `batch_runs` (`core::graph::coverage`) fills token-budgeted batches with oldest uncovered teacher-prose messages.
3. Per batch, extractor (a job on the learner's agent, [5.4](05.4-background-jobs.md)) submits new propositions, reasoning chains and `reteaches`.
4. Merger (`merge_findings`, `core::graph::merge`, deterministic) appends results.
5. Coverage is checkpointed for what merged.
6. When a run ends that merged something, or that read its text to the end and found nothing new, topic grouping is scheduled for that graph (`schedule_topic_grouping`, debounced 20 s).

A failure at any step checkpoints nothing, so the text stays uncovered. The next trigger reads it. Without one, the minute check does (`retry_failed_reads`, `services::turns::agent_catch_up`): 10 minutes after the failure, and the wait doubles with each failure in a row, up to 4 hours. This also covers the rebuild after a lesson moved to another space.

| State when the wait is over | What happens |
|---|---|
| The learner stopped the run | It is not read again until the next trigger |
| The graph is off, or the space is closed | The lesson keeps waiting |
| A reply or a run of the lesson is going, or it already waits for its 5 idle minutes | Nothing; that work comes first |
| The lesson was deleted, or no longer teaches facts | It is dropped |

The waits are in memory only: the next start reads every lesson with text left (`catch_up_lessons`).

### What the extractor sees

Teacher prose only: plain paragraphs under the session title, no learner messages, thinking, tool calls, tool results or quiz blocks. Coverage fingerprints, slot tokens and batch budgets come from the same selection (`message_view_lines`, `core::graph::coverage`), so "covered" means "what the extractor saw". A quiz answer or learner edit never opens a run; only an edit to teacher prose reopens its message.

The prompt is a short `SESSION_PREAMBLE` or `NOTES_PREAMBLE`, then a goal and a selection rule of its own, then the chain, graph and submit rules both share, assembled in `agent::extraction::findings`. Notes keep definitions, formulas and claims even with no derivation, and make chains only for reasoning the notes give; a session keeps its own goal. Beside the text it lists:

- `THE GRAPH SO FAR`: this source's merged propositions and chains, ids as they are (none for a source's first stretch).
- `RELATED IDEAS`: about 25 existing ideas from other sources, picked by local search (`related_facts`, embedding and BM25 search in `crates/search`).

The extractor references those ids instead of restating them, and lists ideas it teaches again under `reteaches`. Each stretch builds on every earlier merge, so a source's batches run strictly in order.

`core::session::session_markdown` renders a whole lesson for the markdown export and the Ask page chat's `read_lesson` tool. A PDF the learner sent is its name in the export, and its path too for the agent. A written answer is followed by the teacher's grade, with its note for the agent, and by the right answer, which the learner's export leaves out until the grade is there. Extraction does not use it.

### Propositions and chains

- A proposition is an objective fact about world (id, name, statement, optional aliases). Nothing about learner's understanding is stored.
- A chain is a set of premises that jointly entail a conclusion. Independent arguments for one conclusion are separate chains; a conclusion can be a premise elsewhere.
- Chains are stored as submitted in `chains.jsonl`. No typed edge is stored; every arrow on screen derives from a chain.
- Chain endpoints may be fresh local ids or existing `n_` ids. The merger's per-job id map passes existing ids through.

The submit step checks these rules and returns an error the model fixes within its turns:

- every premise and conclusion id resolves to a submitted proposition or existing idea
- premises are not empty; a chain does not reference itself
- every `reteaches` id is an existing idea
- `propositions`, `chains` and `reteaches` are present, even when empty

The submit agent repairs payloads that arrive as strings before checking (`heal_encoded_arguments`, `core::session::argument_heal`, called from `agent::extraction::submit_agent`).

### The duplicate check

The first submit that passes the rules is checked once against the facts the graph holds (`core::graph::duplicates`, `agent::extraction::duplicate_check`). No model runs for the check.

1. A new proposition is flagged when an existing fact has the same name (lower case, spaces collapsed), or when the two "name: statement" texts score a cosine of 0.92 or more (`Search::similar_facts`).
2. Nothing flagged: the submit is merged.
3. Something flagged: the submit returns a notice listing each flagged proposition with at most 3 existing facts as `id | name | statement`. The notice is a plain tool result, not an error, and it does not use one of the turns kept for rule errors.
4. The extractor submits again. A proposition that is the same idea as a listed fact is left out, and that fact's id goes in chains, `tests` and `reteaches`. This submit is merged without a second check.

A search failure skips the check and the submit is merged. Duplicates stored before this check stay separate nodes.

### What the merger writes

- Each new proposition becomes a node.
- Each valid `reteaches` id gets a credit line with this source's provenance, so source counts toward that idea.
- Chains dedupe by sorted premises plus conclusion. A known argument found again appends under same `arg_` id, provenance combined.
- Every added line is flushed to the disk before the source counts as read, so a power cut never leaves a read source without its facts.
- The merger does not compare names or statements. Duplicates are caught before it, by the duplicate check.

### Chain simplification

`chains.jsonl` keeps every chain a source stated. Each read of a graph (`get_graph`) runs `simplify_chains` (`core::graph::simplify`) and leaves out provably redundant chains: those whose premises already derive their conclusion through the other kept chains. So a chain shows again as soon as a deletion takes away the chains that made it redundant.

- Chains with most premises, then newest, are checked first, so leanest and earliest derivation stays.
- A chain that is left out never helps derive another, so two chains deriving each other never both go.
- Example: `[A,B]⟹X` plus `[X,C]⟹Y` make `[A,B,C]⟹Y` redundant. `[A]⟹Y` next to `[A,B]⟹X` and `[X]⟹Y` stays, because A alone never reaches X.

The merger skips one kind of redundant chain: a new one that names a fact removed while the extractor was reading, when the submit neither teaches that fact nor names it in a chain that shows. Saving it would bring the removed fact back with no link on screen.

### Jobs and the graph lock

Every batch of a lesson and every part of a notes file is its own job, with its own row, usage record and failure.

- Extract and merge run inside one process-wide graph lock (`with_graph_lock`, `agent::extraction::extraction`). The extractor reads live graph, so two at once would miss each other's additions. A job waiting for lock shows the `waiting` phase.
- Removing a file's or a lesson's facts does not wait for this lock, so it can happen while the extractor reads. A removed fact that the submit still names then comes back under its id with only this source's credit, as if the merge had come just before the removal. The merger knows it from the graph the extractor was shown.
- One failing job leaves its messages uncovered and re-runnable while others still merge.
- Abort stops whole source at first abort, also while waiting for lock. Jobs that merged keep their checkpoints.
- The teacher's sheet shows one row per job, with a `(2/5)` suffix for parts. Each job saves its own usage record, failed jobs included.
- Run registry (`agent::extraction::extraction_runs`) feeds activity feed, coverage menu and abort.

### Coverage

Each message's view is hashed into the lesson's `coverage.jsonl`. Covered means a run merged on exactly that content; uncovered is the difference. The prompt shows a richer markdown version, kept apart on purpose so a presentation change never reopens covered history. `sessions.jsonl` also gets a checkpoint per merged run.

### Notes and space files

The same pipeline reads notes and space files:

- Notes come in through the Graph page's Add files or the Ask page chat's `import_notes` tool. A notes file's source id is `src_` plus first 12 hex of sha256 of its path. A "No space" re-import reads whole file again and adds to that source. An import from the Graph runs on when the learner leaves Unsorted's Graph; a file that fails is named over that Graph while it shows, else in a notice, which waits for the next window when none is open. In a space, `import_notes` writes through `write_agent_file` (`services::spaces`), like `add_space_file` with text: it replaces only a file marked `written` and refuses any other file of that name (learner's own, or notes an older version imported; nothing stored tells those two apart).
- A space file's source id is unique per space. A changed or removed file has its old facts removed first (`delete_source_traces`), then is read again. While the facts cannot be removed (a full disk), the file stays in the space, so the removal can be tried again.
- Notes split at line boundaries under same token budget; each chunk runs as its own job, in order, under graph lock. No model call carries a whole file.

### The read side

The graph view and the progress read (`graph_view` and `progress_for` in `services::graph`) read the ledgers and never write.

- `graph_snapshot` merges ledgers; `derive_view` (`core::graph::graph`) rebuilds view on every read.
- Each stored chain becomes an implication node (id is its `arg_` id, name `⟹`) with arrows premises to implication to conclusion. A chain with a deleted member drops out.
- Two arguments for one conclusion stay two implication nodes.
- Clusters are birth sessions: a fact joins cluster of lesson or notes file that created it (`birth_session_partition`, `core::graph::session_clusters`). All facts lists each fact under the chat or notes file of its cluster.
- How well learner knows a fact derives from lesson answers at read time (`services::graph::progress`, `core::study`). Nothing writes learner state into graph.

### Deletion

- Deleting a proposition removes every stored chain referencing it, as premise or conclusion.
- Deleting an implication node (any `arg_` id) removes exactly that stored chain.
- One delete question (`crates/app/src/pages/graph_all_facts.rs`, drawn by `crates/app/src/kit/graph/delete_ask.rs`) is asked from All facts' Delete or a fact panel's Delete, and grows out of the foot of the one that asked. It keeps each fact's space from the moment it is asked and deletes only the facts it shows. A fact deleted, or gone from the graph in the background, leaves the question; a fact the service no longer has counts as deleted; a delete that stops partway says how many went and how many are left, so pressing Delete again sends only the rest. Leaving the Graph drops the question while its delete runs on, and a failure after that is said in a notice. When the last fact goes, All facts closes through its leave and hands focus back. The topic sheet's fact rows only open the fact.

### The teacher's graph tool

Every lesson kind has one graph tool, `search_graph` (`agent::tools::graph`):

1. It searches only the lesson's own graph: its space's, or "No space" for a lesson with no space.
2. With a query it ranks facts by meaning and keywords (`search_facts`, `crates/search`); without one it gives the newest facts.
3. It returns at most 8 facts and at most 8 chains whose conclusion or a premise is among them, as "premises → conclusion".
4. Each fact is `{id, name, statement, from, asked}`. `from` is `files`, `lessons` or `both`, read from the fact's provenance (`fact_from`). `asked` is the learner's latest answer on the fact from the Progress read (`right`, `hinted`, `wrong`, `dontKnow`), or `never`. The graph holds what files and lessons say, so a fact never asked is not one the learner holds.

Its body is `services::graph::graph::search_graph`, shared with the Ask page chat's tool of the same name (§8.1). The graph switched off (Settings, Teacher, Graph: the `graph.enabled` setting) removes it from every lesson. Besides the tool, a study lesson starts with the `[Session context]` and `[Study plan]` notes (§7).

### The Graph page

`/graph` is one picture of the space and how it connects, fitted to the window, over one quiet line at the window's foot. The page never scrolls. The layout is worked out by the app from the progress read and the graph view; the same data and the same moved topics always give the same picture. Only the places the learner dragged topics to are stored.

| Part | File | What it does |
|---|---|---|
| Page | `crates/app/src/pages/graph.rs`, `graph_actions.rs`, `graph_keys.rs`, `graph_all_facts.rs`, `graph_spaces.rs` | Loads the data (`crates/app/src/records/graph.rs`), holds Find's state, the foot line, All facts with its picked facts and the question before a delete (`graph_all_facts.rs`), and holds the camera's latest flight (the picture asks for picks, the foot line and Find for the whole space). `graph_keys.rs` holds the keys: the picture is one stop of the Tab order, the arrows move to the nearest topic that way, and Enter or Space opens the lit one. Zoomed in, an arrow to a topic outside the view moves the camera just far enough to show it, at the same zoom (`cam_showing` in `crates/app/src/derive/graph.rs`). The keys start from the topic an arrow reached or a pick opened, whichever came last. |
| Top bar | `crates/app/src/look/quiet/graph.rs`, `crates/app/src/look/quiet/top_bar/menus.rs` | On a space's Graph, the same keys as the space's page; with no space, Add files once the graph has facts; an empty one has that key on the page. |
| Foot line | `crates/app/src/kit/graph/bar.rs`, `crates/app/src/kit/graph/foot_slots.rs` | The counts, All facts, Find, All spaces, Reset layout, Whole space and the zoom keys at the right. Opening Find hides the other action keys (out 110 ms, back 160 ms, inert while leaving) and grows the field (150 to 320 points plus Close) into their room so the foot's lines never change; while nothing is typed the counts stay, and while something is typed it says what matches. Escape and Close bring the keys back and focus the Find key. Zoomed in, the counts are what is in view and Whole space flies out. With one topic in view the line reads its name, cut at 200 points, and how many of its facts are lit ("16 of 18 lit"). Before any topic it counts only facts. Facts in no topic yet are never called a topic: when only they match or are in view, the line counts them alone. How many lines the foot takes depends on the window's width alone (`crates/app/src/derive/graph_foot.rs`): each part is counted at its widest, so moving the camera, opening Find, the counts changing, or Whole space coming and going never change the foot's height or the picture's. On a narrow window the zoom keys take the second line first. Resized across that point, the foot's height and its parts' places ease to the new lines. |
| Picture and panel | `crates/app/src/look/quiet/graph.rs`, `crates/app/src/kit/graph/panels.rs`, `crates/app/src/kit/graph/reveal.rs` | The page measures the room (its width, its height down to 16 px above the foot line, and how far the page reaches past it). `graph.rs` floats the picked topic's or fact's panel at the picture's left on a room 1000 px wide or more, and tells the camera the room beside it (`room_beside_panel`, `CamFrame::room` in `crates/app/src/derive/graph.rs`); on a narrower room the panel is a slip under the picture, which gets the room above it. The panel's travel, its glide and what steps in are timed in `reveal.rs`, with the travel shared with Follow's slip (`crates/app/src/motion/travel.rs`). |
| Picture | `crates/app/src/kit/graph/canvas.rs` | Every fact is a square star, grouped by topic with the topic's name under it, or over it where another name takes the room under it; lines join topics that build on each other and stop at those topics' names. Topics are pressable on top. Zoomed in, it adds no words except the pointed fact's name tag, and it is drawn past its box: out to the window's sides, dissolving in 24 px pixel dither just under the tab row and just above the foot line. Stars drawn past the box are pointed at, clicked, dragged and zoomed like the rest. Before any topic the facts are plain squares with no name, and one line under them says the teacher sorts them into topics next (with fewer facts than the app sorts, the progress read's `min_facts_for_topics`, it says topics appear at that many); while the grouping run goes the work frame says it instead. A square opens its fact alone, with no back key. |
| Layout | `crates/app/src/derive/graph_layout.rs` | Where groups sit (by a topic's `column`, start on the left), and which lines are drawn and how they route around names (`graph_figures.rs`). Facts with no topic yet (only Ungrouped) stand loose, twice as far apart, in the middle of the page. Pure, unit-tested. |
| All spaces | `crates/app/src/pages/graph_spaces.rs`, `crates/app/src/records/graph_spaces.rs`, `crates/app/src/derive/graph_layout/spaces.rs`, `crates/app/src/kit/graph/space_names.rs` | The All spaces key in the foot line widens the Graph to every open space, the open space first and the facts in no space last as one group named Unsorted while there are any; closed spaces are left out. Each topic and fact keeps its space (`GraphData::home`), so Study, Build facts, a file chip, a fact's source and a delete act in that space. Every space has its own Ungrouped topic under one id, so a topic id an earlier space holds takes its space on when joined, and Study sends the id the space knows (`GraphData::own_ids`); Find, All facts and the counts take in every space. Each space's topics are one group with the space's color square and name over it (a hollow square for Unsorted); an open space with no facts yet keeps a small place of its own, its name with "No facts yet" under it. The window keeps the open space's tint. The open space is laid out for the room as on its own Graph and the others share its star size (when the open space has no facts, the first space that has them sets it, and the camera's closest view is the usual one); each keeps only the room its topics take, set in rows, with screen room kept for the names however small the picture is drawn. So on the frame the wider picture lands the camera shows the open space exactly as it was and then flies out to the whole while the other spaces fade in; pressing the key again flies back to the open space as they fade out, and only then is the open space drawn alone. A wheel, pinch or drag that stops the flight back does not stop the way back: it ends once the flight and the fade are over (a glide the wheel started is stopped as the open space's picture lands), and a space fading out takes no clicks. Escape, 0 or closing a panel during the way back flies to the open space, not to the whole of the picture being left. A panel open across the change stays, and closing it then flies to the whole picture, since the view it was opened from was a view of the other one. A space whose read fails is left out and named in a line over the picture; when no space read has a fact the key turns off again and the open space is read again alone, naming any space that could not be read until the key is pressed again. While it widens or narrows, the foot line shows the whole picture's counts, and the camera may always come as close to the open space as its own Graph allows. Topics are not dragged there; the open space's saved places are shown and never changed. Leaving the Graph turns it off. |
| Fit | `crates/app/src/derive/graph_layout.rs` | The scale that fits the picture in its room: smaller when it is too tall, never larger. Names that would be under 11 px are not drawn at rest. Pure, unit-tested. |
| Reveal | `crates/app/src/kit/graph/reveal.rs` | When each cluster, name and line inks in as the tab opens. When the first topics arrive, each fact travels from its loose square to its place while names and lines ink in. Pure. |
| Camera | `crates/app/src/derive/graph.rs`, `crates/app/src/derive/graph_glide.rs`, `crates/app/src/pages/graph.rs`, `crates/app/src/pages/graph_glide.rs` | Zoom and pan: the wheel or a pinch zooms toward the pointer and glides to its target, a drag pans while zoomed in and coasts on after release, a pick flies in. The maths (including the coast's and the zoom's, in `derive/graph_glide.rs`) is pure and unit-tested; the camera outlives the picture while a small room shows a panel in its place. |
| Figure | `crates/app/src/derive/graph_figures.rs`, `crates/app/src/kit/graph/canvas.rs` | Near, each topic is a figure: its facts placed by what they need, its links as lines, a fact's path. The maths is pure and unit-tested; the canvas glides facts into place and draws lines, arrows, facts and the pointed fact's name tag. |
| Moon | `crates/app/src/kit/graph/mod.rs` (`paint_moon`) | A fact's moon, drawn smooth: a disc lit from the right a quarter for each of its last four answers that was right, in its latest answer's color. Every moon on the Graph is drawn by it. Its rims are lifted to the words' floor on the page at its lightest. |
| Name tag | `crates/app/src/derive/graph_figures.rs` | Where a pointed fact's name tag goes. Pure, unit-tested. |
| In view | `crates/app/src/derive/graph_figures.rs` | What the foot line counts while zoomed in: a topic counts once half its facts are in view, and facts in no topic yet count only while no topic has a fact in view. The count is pure and unit-tested. |
| Panels | `crates/app/src/kit/graph/panels.rs` | The picked topic: its name, count line, each fact as its moon (pointing shows the fact's name, a click opens it), the sure-miss note, the topics it needs first and leads to as chips, linked space files (both extracted sources and 0-token locally linked searchable files, with a Build facts key when any linked file has not extracted facts yet), its note's key and Study. The picked fact: its moon (the picture's moon drawn large) with its answer line under it, its name and statement (once when they are the same words), the facts it builds on and leads to as chips, one key named after its file or lesson (a PDF opens, any other file shows in the file browser, a lesson opens), and Study. Over the card, a key with the topic's color square and name goes back to the topic. Past six links in all, the rest fold behind a chip with how many more. |
| No facts yet | `crates/app/src/look/quiet/graph.rs` | In a space: "Start a chat or add files to build your graph.", with New chat (a new chat in the space) and Add files (the space's page). In Unsorted, where no chat goes: "Files you add here build this graph, and each chat builds the graph of its space.", with Add files (the notes picker). While the graph reads, "Loading your graph…" fades in only after 240 ms. |

What the learner does:

1. Pointer on a topic: its lines light up with arrows and the rest dims, both on the 100 ms hover tone; from one topic to the next the dim holds, and it lifts in 100 ms once the pointer leaves the topics. Pointer on a fact: the facts it builds on light up. Near, pointing at a fact shows its name on a tag instead (below).
2. Click a topic: the topic's panel travels up from past the room's foot by its own height (220 to 320 ms by height), its moons stepping in left to right. On a room 1000 px wide or more it floats at the picture's left, 600 px wide, and the camera flies in until the topic, drawn as its figure, fills the room beside the panel; the picture keeps its layout. On a narrower room it is a slip across the picture's foot, the picture re-fits above it with one short fade, and once the slip's height is known the camera fits the topic again. A topic in the panel's Needs first or Leads to flies the same way. Its links fold behind an "N more" chip past six links in all (`LINK_BUDGET` in `crates/app/src/kit/graph/panels.rs`); the chip shows them all. Where the room above the foot is under 398 px tall (496 px on a room under 1000 px wide) the panel takes the picture's place; under 760 px wide (more at a larger text size, by as much as the words grow), and beside the picture, it is one column (`panel_place` and `PANEL_STACK_W` in `crates/app/src/derive/graph.rs`).
3. Click a fact (a star or moon in the picture, a moon in the topic's panel, or a chip in a fact's panel): its fact panel opens, with its topic picked, and the camera flies to the topic unless the fact is already near and in view. The topic's tab on the slip goes back to the topic; when a new grouping puts the open fact in another topic, the tab and a camera on the old topic follow it there. A panel that replaces another keeps the slip: the slip's edge glides to the new height, its blocks step in top to bottom, and under a docked slip the picture re-fits once to the final height. Each time a fact opens its moon fades in, and its link chips step in left to right; opening "N more" glides the edge up with everything already shown riding it, and steps in only the new chips as they come up from the foot (`crates/app/src/kit/graph/reveal.rs`). A panel there when the page first draws is simply there.
4. Close: the panel's Close, Escape (the fact first, then the topic), a click on empty picture, or a click on the picked topic again. Closing flies back to the view before the first fly-in. A sky laid out anew while the panel is open (a new grouping, Reset layout, another window size) takes that view along with the topic nearest its middle, and closing flies to the whole space when the new sky has none of the old topics. When the open topic leaves the graph (its last fact is deleted, or a new grouping drops it) its panel closes, and a camera on it flies back to the whole space. The slip (or the panel shown alone) leaves downward in 110 to 160 ms, held on screen until it has left, over the picture, which takes the whole room with its fade as the panel starts to leave. With reduced motion the panel comes and goes at once.
5. Zoom by hand: the wheel or a pinch zooms toward the pointer. Zoomed in, a drag pans, from a topic's name too (a press that does not move is a click). Whole space in the foot line, or Escape with nothing open, flies back to the whole space; a panel stays open. When the window changes shape or new data lands the sky is laid out again at once: the camera stays on the open topic, and a view zoomed in by hand keeps the topic nearest its middle, of those still in the graph, at the same place in the picture (`kept_view` in `crates/app/src/derive/graph.rs`). Reset layout glides the topics back, and the camera flies along with that topic. A topic the learner dragged keeps its saved place in every new layout, and one laid out on top of it stands aside (`resting_positions` in `crates/app/src/derive/graph_drag.rs`).
6. Find, in the foot line beside All facts: clicking Find or pressing `⌘F` hides the other action keys and grows the field into their room; the counts stay while nothing is typed, and typing flies the camera to the whole space. Topics and facts that don't match dim, the picked topic never does, and the counts show what matches. Typing that matches nothing says "Nothing matches". A topic or fact matches as Search matches a chat's title (`fuzzy_score` in `crates/app/src/derive/search.rs`): its name, or a fact's statement or one of its other names, holds every typed word in any order. Ungrouped is never found by its name, only its facts are. All facts' search uses the same rule.
7. Stop finding: Close or Escape (it clears the typed text, keeps any open panel, brings the foot's keys back and focuses the Find key). The counts come back.

Zooming in adds no words: facts are named only by their panel and the name tag, and the far view (zoom 1) is unchanged. By the star gap on screen:

| Star gap | Facts | Lines |
|---|---|---|
| Under 28 px | Square stars in their clusters. | Faint lines between topics. |
| 28 px and up (near) | Squares glide into their topic's figure, basics at the bottom. Facts no link in the topic reaches (loose) sit in rows under it. | One line for each link inside a topic, from the fact it needs (lower) to the fact built on it (higher). Links to other topics are not drawn. |
| 44 px and up | Each fact a moon: its phase is how many of its last four answers were right (0 to 4), and never asked is an empty ring, with a dot once its lessons hold it. | The same, with a small arrow pointing up on each line. |

A fact is lit when its latest answer was right. A line is lit when both its facts are lit, half lit with one, and a faint ghost with none.

Near, with a fact pointed at or open in its panel, the facts it needs stand out solid, the facts it leads to are dashed, and the rest dims. Pointing also shows the fact's name on a one-line tag (at most 44 letters), except for the fact whose panel is open. The tag takes the first of right, left, above and below that stays inside the picture and covers no star; when every side is crowded it hangs above the topic with a dotted leader down to the fact.

Zoomed in, a topic name or the name tag that would cross the dissolving top or bottom is not drawn there; the foot line names the topic instead. The name tag stays inside the box; a fact drawn past the box's side gets its tag at that edge, level with it. The foot line counts only what is in the camera's view, not the wider drawn area.

On a picture too tall for its room, a name drawn under 11 px waits until its topic is pointed at, picked or lit by Find, and then shows at full size.

The picture inks in once each time the tab opens, in 0.9 s (a change to the graph, Find or a pick never replays it). The page reads the reveal's clock from the Graph page (`RevealClock`), so the copy of the page that travels out as another page comes in shows the picture as it was left. A flight takes 0.3 s. Flying into a topic, its facts glide into their figure places in 0.36 s, and its lit lines draw in from the basics up over 0.6 s, starting after the flight. With reduced motion there is no reveal, a flight is a jump, and the figure shows at once with nothing moving.

A graph change keeps the pick; a picked topic or fact that is gone closes its panel.

The topic grouper (`agent::extraction::topic_grouper`, scheduled by `services::graph::topics`) groups a graph's facts into topics. It labels each topic's material as term, procedure, concept or proof. Every run appends a full snapshot to `topics.jsonl`. Older snapshots may have no material. A topic keeping its id across a regroup keeps its stored material (`repair_topics`, `core::graph::topics`). No layout is stored.

A run is asked for when facts are written, when a space's file queue drains, at the app's start, when a closed space is reopened and when the graph is turned back on. A run that fails is asked for again after 10 minutes, and the wait doubles with each failure in a row, up to 4 hours (`retry_failed_groupings`). A run that was stopped is not.

A run does one of three things:

| When | What runs | Model call |
|---|---|---|
| First grouping, or a space's file queue just drained | The grouper gets every fact and the current topics | Yes |
| New facts that all have a chain neighbor in a topic | Each joins the topic most of its neighbors are in (`place_new_facts`) | No |
| New facts, some with no grouped neighbor | The rest are placed as above; the grouper gets only the loose facts, and each topic as its name and six of its facts' names (`add_placements` merges its answer) | Yes, a small one |
