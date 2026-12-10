# How fleet works: diagrams

This page explains fleet with pictures, for someone who has never read its code. It has three
parts:

1. **The parts** (section 1): what runs where, and who talks to whom.
2. **State diagrams** (sections 2 and 3): the states each thing can be in, and what moves it from
   one state to the next.
3. **Sequence diagrams** (section 4): step by step, who calls whom when you do something.

Read the glossary first; every diagram uses its words. Paths in the notes (`registry.rs:68`)
point at the code under `crates/fleet-core/src/` unless they say otherwise.

## 0. Glossary

| Word | What it is |
|---|---|
| **fleet** | A tool that runs AI coding agents for you, each in its own terminal, on your laptop or on rented cloud machines, and shows them all in one place. |
| **Harness** | The agent program itself: opencode, Claude Code or Codex. Fleet starts it, watches it and can type into it. |
| **TUI** | A full-screen program in the terminal. Each harness draws one; fleet's own `fleet tui` is one too. |
| **Task** | One goal, for example `fix-limiter`. It has one git branch and at most one merge request. |
| **Workspace** | One checkout of the task's branch on one machine, with at most one agent and any number of terminals. |
| **Agent** | One conversation with one harness, running in a workspace. |
| **Terminal** | A shell window next to the agent (`term-1`, `term-2`, ...). |
| **Address** | A name for a thing: `fix-limiter` (task), `fix-limiter/claude` (workspace and its agent), `fix-limiter/claude/term-1` (terminal). |
| **Preset** | A named recipe for starting a task: which harness, mode, model, machine and prompt (`start`, `review`, `explain`, or your own). |
| **Machine** | Where a workspace lives: `laptop` (this computer) or a cloud machine (an InstaBox). |
| **tmux** | A program that keeps terminal programs running with no window open. Fleet runs every agent and terminal inside it. |
| **Host session** | The tmux session of one workspace, named `<task>+<workspace>`, with one window per process (`agent`, `term-1`, ...). |
| **Viewer session** | A temporary tmux session (`<host>~<viewer>`) a window uses to show a host session without disturbing other viewers. |
| **Registry** | Fleet's database (`fleet.db`, SQLite): what you asked for (tasks, workspaces, agents, terminals). |
| **Snapshot** | What is actually running right now, collected from processes, tmux, git, the forge and cloud machines, joined with the registry. |
| **Fleet server** | One background program per computer that takes a snapshot every few seconds and serves it over HTTP to every client. |
| **Client** | Anything that talks to the server: the command line (`fleet ...`), the TUI, the desktop app. |
| **Hook** | A command a harness runs on its own events (a tool call, a permission prompt). Fleet's hook writes what happened into a state file. |
| **State file** | `<data>/agents/<pid>.json`: what one agent is doing (busy, waiting for permission, asking a question, showing a plan). |
| **Plan** (close plan) | What a close would do, shown before it is done. Applying the plan does exactly that, once. |
| **Pending step** | A change (today only a rename) fleet could not make because a machine was unreachable; it is made the next time fleet reaches that machine. |
| **Chat** | The desktop app's view of an agent as a conversation, the same for every harness. |
| **Chat hub** | The part of the server that follows one agent's conversation and streams changes to every open chat. |
| **Held prompt** | A Claude permission prompt or question fleet keeps back for a moment so the chat can answer it. |
| **Plannotator** | A plan review tool agents open in a browser; fleet notices it and marks the agent as waiting for a plan review. |
| **Forge** | GitLab or GitHub: where merge requests (MRs, PRs) live. |

## 1. The parts

### 1.1 Who talks to whom

```mermaid
flowchart LR
    subgraph you["You"]
        cli["Command line<br/>fleet new, fleet ls, ..."]
        tui["fleet tui"]
        desk["Desktop app<br/>(Tauri + React)"]
    end

    subgraph laptop["This computer"]
        server["Fleet server<br/>snapshot loop + HTTP API<br/>127.0.0.1:7788"]
        disc[("server.json<br/>server.token")]
        reg[("Registry<br/>fleet.db")]
        cfg[("Config<br/>init.lua + shipped defaults")]
        engine["Snapshot engine"]
        tmux["tmux<br/>host sessions"]
        harness["Harness<br/>opencode / Claude / Codex"]
        state[("State files<br/>agents/&lt;pid&gt;.json")]
        git[("git worktrees")]
    end

    subgraph cloud["Cloud machine (InstaBox)"]
        rtmux["tmux + harness"]
        pub["fleet machine publish"]
    end

    forge["GitLab / GitHub"]

    cli -- "reads: HTTP<br/>writes: in its own process" --> server
    tui -- "reads: HTTP + events<br/>writes: in its own process" --> server
    desk -- "reads and writes: HTTP" --> server
    cli & tui & desk -. "find the server" .-> disc
    server --> engine
    engine --> reg
    engine --> tmux
    engine --> state
    engine --> git
    engine --> forge
    engine -- "machine metadata" --> cloud
    server --> cfg
    tmux --> harness
    harness -- "hooks / plugin" --> state
    pub -- "publishes agent state<br/>as machine metadata" --> cloud
    server -- "ssh: tmux, git" --> rtmux
```

- **One server per computer.** Clients find it through `server.json` (its address) and
  `server.token` (a secret; every request carries it). The TUI starts one if none runs.
- **Reads go through the server.** It takes a snapshot every few seconds, splits it into lists
  (`agents`, `tasks`, `workspaces`, `reviews`, `machines`, ...) and tells clients which lists
  changed.
- **Writes.** The desktop app writes through the server's HTTP routes. The command line and the
  TUI make their changes in their own process, using the same code (`cmd::*`); the server sees
  the result on its next snapshot.
- **Cloud machines** run the same tmux and harness. A small `fleet machine publish` loop on the
  machine reports what its agents do, as metadata on the machine, which the laptop reads.

### 1.2 What is stored, and how it nests

```mermaid
erDiagram
    TASK ||--o{ WORKSPACE : "has"
    WORKSPACE ||--o| AGENT : "runs at most one"
    WORKSPACE ||--o{ TERMINAL : "has"
    WORKSPACE }o--|| MACHINE : "lives on"
    WORKSPACE ||--o{ PENDING : "may wait for"
    TASK }o--o| REVIEW : "kind review: reviews one MR/PR"

    TASK {
        string name "fix-limiter (old names kept)"
        string kind "start or review"
        string branch "fix/limiter (none for a review)"
        string project
        string preset
        time closed_at "set when closed"
    }
    WORKSPACE {
        string name "usually the agent profile: claude"
        string machine "laptop or a cloud profile"
        string path "the checkout folder"
        string host "tmux session task+workspace"
        string local_branch "branch+workspace when not the first"
    }
    AGENT {
        string harness "opencode, claude or codex (fixed)"
        string model
        string mode "plan, build, yolo or custom"
        string conversation_id "resumed on restart"
        int port
        bool stopped "you stopped it"
    }
    TERMINAL {
        string name "term-1"
        string command "optional"
    }
    PENDING {
        string kind "rename"
        string args "the step, as JSON"
        int attempts
    }
```

What is **not** stored, but worked out on every snapshot: whether an agent is running, what it is
doing (its activity), the task's overall state, the review's status, and the git sync state.

## 2. State diagrams: the whole thing at once

One task, from the moment you start it to the moment you close it. The boxes inside are the
workspace and agent states covered in detail in section 3.

```mermaid
stateDiagram-v2
    direction LR
    [*] --> Task
    state Task {
        direction LR
        [*] --> Open
        Open --> Parked : last workspace closed
        Parked --> Open : fleet task reopen, or add a workspace
        Open --> Closed : close the task (after its plan)
        Parked --> Closed : close the task
        Closed --> [*]
        state Open {
            [*] --> Workspace
            state Workspace {
                [*] --> Reserved : records written, port chosen
                Reserved --> Live : checkout + tmux + agent started
                Reserved --> Failed_create : a step failed
                Failed_create --> [*] : records closed again
                Live --> WsClosed : close the workspace
                WsClosed --> Live : reopen
                state Live {
                    [*] --> AgentRunning
                    AgentRunning --> AgentStopped : fleet stop
                    AgentRunning --> AgentCrashed : process gone, not stopped by you
                    AgentStopped --> AgentRunning : fleet restart
                    AgentCrashed --> AgentRunning : fleet restart
                    AgentRunning --> AgentPaused : its cloud machine paused
                    AgentPaused --> AgentRunning : machine resumed
                }
            }
        }
    }
    Task --> [*]
```

- **Parked** means the task is open but has no workspace; nothing runs, nothing is lost.
- **Closed** removes the worktree, the local branch (never the remote one) and the tmux session,
  after showing you the plan.
- An agent's harness never changes. Changing its model restarts it on the same conversation.

## 3. State diagrams, one per thing

### 3.1 What an agent is doing (activity)

Worked out from the harness on every snapshot (`model.rs:49`). The order matters: a waiting
state wins over working.

```mermaid
stateDiagram-v2
    direction LR
    [*] --> None : no session yet
    None --> Idle : session exists
    Idle --> Working : you send a message
    Working --> Idle : turn finished
    Working --> WaitPermission : asks to run a tool
    Working --> WaitQuestion : asks you a question
    Working --> WaitPlan : shows a plan (Plannotator)
    WaitPermission --> Working : allowed or denied
    WaitQuestion --> Working : answered
    WaitPlan --> Working : plan approved or sent back
```

| Harness | Where fleet reads it |
|---|---|
| opencode | its own database and HTTP API, plus fleet's plugin (`assets/fleet.ts`) |
| Claude Code, Codex | fleet's hook (`fleet agent-hook`), which writes the state file on every event |
| all | a probe for Plannotator on the agent's listening ports gives **WaitPlan** |

### 3.2 Whether an agent runs (run status)

```mermaid
stateDiagram-v2
    direction LR
    [*] --> Running : started by fleet
    Running --> Stopped : fleet stop (registry: stopped = true)
    Running --> Crashed : process gone, you did not stop it
    Running --> Paused : its cloud machine is paused
    Running --> Unknown : cloud agent, nothing published yet
    Unknown --> Running : first state published
    Paused --> Running : machine resumed
    Stopped --> Running : fleet restart (same conversation)
    Crashed --> Running : fleet restart
```

### 3.3 The task's overall state (a roll-up, checked in this order)

Not stored: worked out from its workspaces, agents and review on every snapshot
(`taskview.rs:175`). The first rule that matches wins.

```mermaid
flowchart TD
    s([task]) --> a{any workspace?}
    a -- no --> Parked
    a -- yes --> b{an agent waits for you?}
    b -- yes --> NeedsYou
    b -- no --> c{review: CI failed or conflicts?}
    c -- yes --> Failed
    c -- no --> d{all quiet, clean, pushed, CI passed?}
    d -- yes --> Ready
    d -- no --> e{review merged?}
    e -- yes --> Merged
    e -- no --> f{an agent works?}
    f -- yes --> Working
    f -- no --> g{an agent is idle?}
    g -- yes --> Idle
    g -- no --> Stopped
```

### 3.4 Closing: plan, then apply once

```mermaid
stateDiagram-v2
    direction LR
    [*] --> Planned : POST close-plans (shows steps and blockers)
    Planned --> Blocked : dirty, unpushed, unmerged, agent busy, locked
    Blocked --> Planned : fix it, or plan again with force
    Planned --> Applying : POST plans/id/apply
    Applying --> Done : every step done
    Applying --> RolledBack : a step failed, done steps undone in reverse
    Planned --> Expired : 10 minutes pass
    Done --> [*] : a second apply answers 409 already applied
    RolledBack --> [*] : a retry answers 404, plan again
    Expired --> [*]
```

The steps of a local close, in order: close the task record, remove old-name symlinks, stop the
agent, remove the worktree, delete the local branch, kill the tmux session. The one that hosts
the closing process itself goes last.

### 3.5 Renaming, when a machine cannot be reached

```mermaid
stateDiagram-v2
    direction LR
    [*] --> Reaching : rename asked (CLI, TUI, desktop, or an agent in a sandbox)
    Reaching --> Checked : every reachable machine: is the new folder free?
    Checked --> Refused : target taken, nothing changed
    Checked --> Applied : reachable machines renamed (branch, folder, tmux)
    Applied --> RolledBack : one machine failed, earlier ones undone
    Applied --> Pending : a machine was unreachable, step stored for it
    Pending --> Applied : fleet reaches that machine again, step replayed
    Pending --> Pending : replay failed, attempts + 1
    Pending --> Replaced : renamed again meanwhile, new step built on it
    Applied --> [*]
    Refused --> [*]
    RolledBack --> [*]
```

- The git branch is renamed only when every machine is reachable and the branch is not yet on
  the forge.
- The old folder name stays as a symlink, so a running agent keeps working.

### 3.6 A Claude permission prompt (held for the chat)

Claude Code's own dialog cannot be answered through an API, so fleet's hook can hold a prompt
back for the desktop chat. It does so only when you are actually looking at the chat
(`agents/interfaces/held.rs`).

```mermaid
stateDiagram-v2
    direction LR
    [*] --> Deciding : Claude asks (permission or question)
    Deciding --> Released : no chat open, or the agent's terminal is on screen
    Deciding --> Open : a chat is open and the terminal is not on screen
    Open --> Answered : you click Allow, Deny or answer in the chat
    Open --> Released : chat closed, terminal opened, Harness view, or 5 minutes
    Answered --> [*] : Claude goes on without its dialog
    Released --> [*] : Claude shows its own dialog at once
```

- "A chat is open": the chat hub refreshes a `watching` file every 2 seconds while a client
  subscribes; older than 6 seconds counts as closed.
- While a prompt is open, the hook re-checks both conditions every second.

### 3.7 The chat hub (one per agent being watched)

```mermaid
stateDiagram-v2
    direction LR
    [*] --> Loading : first client subscribes
    Loading --> Following : conversation loaded, sent as reset
    Loading --> ShowingStopped : agent not running
    Loading --> ShowingError : load failed
    ShowingStopped --> Loading : agent starts
    ShowingError --> Loading : agent's process or session changes
    Following --> Loading : process or session changed (/new, /clear)
    Following --> BackingOff : live updates ended within 5 s
    BackingOff --> Loading : after 1 s, 2 s, 4 s ... up to 30 s
    Following --> Stopping : no subscriber for 30 s
    Stopping --> [*]
```

Updates it streams: `reset` (the whole conversation), `upsert` (one item), `append` (streamed
text added to an item), `remove`, `status`. A client that falls behind gets a fresh `reset`.

### 3.8 A cloud machine

```mermaid
stateDiagram-v2
    direction LR
    [*] --> Starting : create
    Starting --> Running
    Running --> Paused_user : pause
    Running --> Paused_idle : idle for idle_min
    Running --> Paused_maxrun : ran max_run_min
    Paused_user --> Starting : resume
    Paused_idle --> Starting : wake (fleet needs it)
    Paused_maxrun --> Starting : wake
    Running --> Stopped : stop
    Stopped --> Starting : start
    Running --> Cooldown : provider limit
    Cooldown --> Running : time passes
    Running --> Error
    Running --> Gone : delete (its workspaces are closed)
    Stopped --> Gone : delete
    Gone --> [*]
```

`keep` holds a machine awake for an hour; `idle` cycles the idle limit (10 minutes, 30 minutes,
off).

### 3.9 The fleet server

```mermaid
stateDiagram-v2
    direction LR
    [*] --> Binding : fleet server start, or the TUI starts one
    Binding --> AlreadyRunning : another fleet server holds the address
    AlreadyRunning --> [*]
    Binding --> Attached : server.json written, a client follows events
    Attached --> Unattached : last client leaves
    Unattached --> Attached : a client follows again
    Unattached --> Exiting : 10 s alone (unless persist was asked)
    Attached --> Exiting : fleet server kill, or a signal
    Exiting --> [*] : server.json removed
```

- Attached, it snapshots every `refresh_secs`; unattached, every 30 s. A write wakes it at once.
- It reloads the config when the file changes.
- A client refuses a server of another build: the CLI says so, the desktop asks you to restart
  it.

### 3.10 The desktop app's link to the server

```mermaid
stateDiagram-v2
    direction LR
    [*] --> Connecting : app opens
    Connecting --> Attached : server found, same version
    Connecting --> Error : different version, restart the server
    Connecting --> Attached : none found, so it started one
    Attached --> Reconnecting : event stream dropped
    Reconnecting --> Attached : server back (address and token read again), every list fetched once
    Error --> Connecting : server restarted
```

## 4. Sequence diagrams

### 4.1 Starting a task on this computer (`fleet new`)

```mermaid
sequenceDiagram
    autonumber
    actor U as You
    participant C as fleet (CLI or TUI)
    participant R as Registry
    participant G as git
    participant T as tmux
    participant H as Harness
    participant S as State file

    U->>C: fleet new "fix the limiter"
    C->>C: read config, pick the preset (start)
    C->>C: name the task and its branch (fix-limiter, fix/limiter)
    C->>R: create task, reserve workspace, agent (free port), term-1
    C->>G: fetch origin main, worktree add -b fix/limiter
    C->>G: set push rules and the pre-push hook
    C->>T: new host session fix-limiter+opencode, window term-1
    C->>C: check the port is free, build the launch line (mode, model, brief, prompt)
    C->>T: window agent runs the launch line
    T->>H: start the harness in the worktree
    H->>S: plugin or hook writes what it does
    Note over C,R: if any step fails, the records are closed again
    C-->>U: started fix-limiter on fix/limiter
```

### 4.2 Starting on a cloud machine

```mermaid
sequenceDiagram
    autonumber
    participant C as fleet (laptop)
    participant P as Provider API (InstaBox)
    participant M as Cloud machine
    participant Pub as fleet machine publish (on M)

    C->>C: read the credentials it needs (before anything is created)
    C->>P: find a machine of this profile, or create one
    P-->>C: machine running
    C->>M: deliver credentials (provider exec and file upload, into memory only)
    C->>M: prepare: tmux, lsof, git helpers, clone the repo
    C->>M: write its own fleet config, start the publisher
    C->>M: worktree add, tmux host session, launch the agent (provider exec)
    loop every few seconds
        Pub->>P: publish each agent's state as machine metadata
    end
    C->>P: next snapshot reads that metadata
```

### 4.3 How every client stays up to date

```mermaid
sequenceDiagram
    autonumber
    participant E as Snapshot engine
    participant S as Fleet server
    participant D as Desktop shell (Rust)
    participant W as Desktop window (React)

    D->>S: GET /v1/events (stream)
    loop every few seconds, or at once after a write
        S->>E: snapshot
        E-->>S: processes + tmux + git + state files + forge + machines, joined with the registry
        S->>S: split into lists, hash each one (ETag)
        S-->>D: event changed: agents, tasks
    end
    D-->>W: fleet://changed [agents, tasks]
    W->>D: fetch_list agents (with its ETag)
    D->>S: GET /v1/agents, If-None-Match
    alt list changed
        S-->>D: 200 + new list
        D-->>W: new list
    else same
        S-->>D: 304 Not Modified
    end
```

The TUI does the same with its own HTTP client; the command line asks once.

### 4.4 Closing a task (plan, then apply)

```mermaid
sequenceDiagram
    autonumber
    actor U as You
    participant D as Desktop
    participant S as Fleet server
    participant X as tmux / git / machine

    U->>D: close fix-limiter
    D->>S: POST /v1/addresses/fix-limiter/close-plans
    S->>S: check blockers (dirty, unpushed, agent busy ...)
    S-->>D: plan id + steps + blockers
    D-->>U: shows what will be removed
    U->>D: confirm
    D->>S: POST /v1/plans/{id}/apply
    S->>X: stop agent, remove worktree, delete local branch, kill session
    alt every step worked
        S-->>D: 200 done
    else a step failed
        S->>X: undo the done steps in reverse
        S-->>D: 422 with the reason
    end
    S-->>D: event changed
```

### 4.5 Renaming with an unreachable machine

```mermaid
sequenceDiagram
    autonumber
    participant C as fleet
    participant R as Registry
    participant L as Laptop
    participant M as Cloud machine (off)

    C->>L: reach? yes
    C->>M: reach? no
    C->>L: new folder free? yes
    C->>L: rename folder (old name stays a symlink), tmux session
    C->>R: workspace on laptop: new path
    C->>R: workspace on M: pending rename step
    C->>R: task renamed (old name kept as an alias)
    Note over M: later
    C->>M: any command for this workspace reaches M
    C->>R: pending step for this workspace?
    C->>M: check, then rename
    C->>R: workspace on M: new path, pending step done
```

### 4.6 Starting a review

```mermaid
sequenceDiagram
    autonumber
    actor U as You
    participant C as fleet
    participant F as Forge
    participant R as Registry
    participant A as Review agent

    U->>C: start a review of MR 514
    C->>F: fetch the MR
    C->>R: review task for MR 514 already open?
    alt already open
        C->>A: fetch the new head, check it out, tell the agent what changed
    else new
        C->>R: task review-514 (kind review, no branch)
        C->>C: worktree at the MR head (detached), tmux, agent with the review brief
    end
```

### 4.7 The desktop chat: watching, sending, answering

```mermaid
sequenceDiagram
    autonumber
    actor U as You
    participant W as Desktop window
    participant D as Desktop shell
    participant S as Fleet server
    participant Hub as Chat hub
    participant Ad as Chat adapter
    participant H as Harness

    U->>W: open the agent (Chat view)
    W->>D: chat_subscribe(address)
    D->>S: GET /v1/addresses/fix-limiter/chat/events
    S->>Hub: start the hub if none runs
    Hub->>Ad: load the conversation
    Ad->>H: opencode HTTP API, Claude session log, or Codex app-server
    Hub-->>D: reset (whole conversation)
    loop while it works
        H-->>Ad: new messages, tool calls, streamed text
        Ad-->>Hub: upsert, append, status
        Hub-->>D: the same updates
        D-->>W: fleet://chat
    end
    U->>W: type a message
    W->>D: request POST .../messages
    D->>S: POST /v1/addresses/fix-limiter/messages
    S->>H: send it (opencode control endpoint, Codex app-server, or typed into the TUI)
    H-->>Ad: asks for permission
    Hub-->>W: permission card
    U->>W: Allow once
    W->>S: POST .../permissions/{id} {option}
    S->>Ad: answer it
    Ad->>H: harness goes on
```

### 4.8 A Claude permission prompt answered in the chat

```mermaid
sequenceDiagram
    autonumber
    participant Cl as Claude Code
    participant Hk as fleet agent-hook claude --hold
    participant F as requests/pid files
    participant Hub as Chat hub
    actor U as You (in the chat)

    loop every 2 s while a chat is open
        Hub->>F: touch watching
    end
    Cl->>Hk: PermissionRequest (and waits for the hook)
    Hk->>F: watching fresh? agent's window off screen? not just released?
    alt all yes
        Hk->>F: write request (open)
        Hub->>F: read open requests, show a card
        U->>Hub: Allow
        Hub->>F: write the answer
        Hk->>F: read the answer
        Hk-->>Cl: allow (no dialog)
    else any no, now or during the wait
        Hk->>F: mark released
        Hk-->>Cl: nothing, so Claude shows its own dialog
    end
```

## 5. Where to read more

- `README.md`: every command, the config, the server and the desktop app.
- `openspec/specs/**` and `openspec/changes/**`: the agreed behaviour, requirement by
  requirement.
- `DESIGN.md`: the history of decisions made before OpenSpec.
