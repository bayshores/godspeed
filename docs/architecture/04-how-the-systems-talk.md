## 4. How the systems talk

Each system writes only its own store. Three protocols connect them:

- Turn request: the app sends one input event to Classroom (§5).
- Ack-and-steer: a job tool answers at once, Workbench runs job, result returns into lesson (§5.1).
- Extraction trigger: Classroom tells Library to read new teacher prose (§6).

Study, practice and homework are lesson kinds inside the Classroom, not separate systems (§7). Every lesson reads its own graph through one read-only tool, `search_graph` (§6). A study lesson also starts with the picked facts and their chains in a `[Session context]` note and its topics in a `[Study plan]` note (§7).

```mermaid
flowchart TB
    LEARNER["the learner"]

    subgraph STAGE["Stage: the app's screens (write nothing)"]
        UI["Home, Ask page, space pages, lesson screen, Graph page, teacher panel"]
    end

    subgraph CLASSROOM["Classroom: writes data/chats"]
        TURN["turn pipeline: handle_chat_input"]
        AGENTS["lesson agent: the lesson's session on the learner's agent"]
        CHATS[("data/chats/*.json")]
    end

    subgraph WORKBENCH["Workbench: writes data/jobs"]
        RUNNER["job runner: researcher, demo-builder, pdf-reader"]
        WAKE["wake pipeline: one queue per lesson, in memory"]
    end

    subgraph LIBRARY["Library: writes the graph ledgers"]
        EXTRACT["extraction: extractor, then merger"]
        TOPICS["topic grouper"]
        DERIVE["derivation: snapshot and progress, read only"]
        LEDGERS[("graph ledgers")]
    end

    OUTSIDE["the learner's agent (Claude Code or Codex)"]

    LEARNER -->|"messages, answers"| UI
    UI -->|"handle_chat_input, one input event"| TURN
    TURN --> AGENTS
    TURN -->|"live text as TurnStreamEvent; questions via TurnSettled"| UI
    TURN -->|"save_messages, persist_turn"| CHATS
    TURN -->|"job tool: ack now, run in background"| RUNNER
    RUNNER -->|"result as a steer message"| WAKE
    WAKE -->|"steer the live turn, or fire a wake turn"| TURN
    TURN -->|"trigger_extraction"| EXTRACT
    EXTRACT -->|"reads teacher prose"| CHATS
    EXTRACT -->|"appends facts and chains"| LEDGERS
    EXTRACT -->|"run ended"| TOPICS
    TOPICS -->|"appends topics.jsonl"| LEDGERS
    DERIVE -->|"reads"| LEDGERS
    UI -->|"graph_view, progress_for"| DERIVE
    AGENTS -.->|"the lesson's session"| OUTSIDE
    RUNNER -.->|"a one-off session per job"| OUTSIDE
    EXTRACT -.->|"a one-off session per job"| OUTSIDE
```
