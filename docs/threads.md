# Threads

This replaces builds in the forge. A build today is a set of worktrees on
`forge/<id>` branches with one AI session and a land step that merges each
branch into its base. A thread is the same thing with three additions: its base
can be another thread instead of master, every turn of work is recorded as a
commit, and the conversation is stored with the code. The same mechanism covers
an investigative conversation ("how does this work") that later turns into a
changeset, a changeset made by hand, and preparing the next task while a
previous one is still building.

## Concepts

A **project** is a bare repository in the store, as now.

A **thread** is a branch of work over one or more projects. It has a parent,
which is either another thread or the main branch of each of its projects, and
it starts at a specific turn of its parent (or at a commit on main). Threads
form a tree; there is no other grouping. A thread is in one of three states:

- **open**: it can take turns and be merged.
- **halted**: parked. No worktrees, no AI session, nothing runs. It can be
  unhalted, which puts it back to open.
- **merged**: terminal. Its branch has been merged into its parent's.

A **turn** is one unit of work on a thread and ends with a commit in each
project the turn changed. A turn is one of:

- a **manual** turn: edits made in the editor;
- an **AI** turn: a prompt and the AI's response, including whatever edits the
  AI made;
- a **merge** turn: a child thread's branch merged in, or the parent's branch
  merged in to bring the thread up to date.

A turn that changes nothing in a project leaves that project's commit as it
was, so several turns can point at the same commit. Turns are numbered within
their thread from 1.

The **open turn** is the turn currently being made: manual edits that haven't
been committed yet, or an AI turn still running. A thread has at most one open
turn. Clicking an earlier turn shows the code as it was at the end of that
turn, read only, from git objects, the way the project browser already shows a
revision.

## What's stored where

Everything the forge needs to show or merge a thread is in git, so a clone of
the store's repositories carries the whole history including the discussion.
The forge keeps an index of the threads in memory for the listing views,
rebuilt from the refs when it starts; sqlite keeps only projects, folders,
sessions and api tokens.

### Commits

Each turn's commits carry the discussion for that turn in the commit message so
it is visible to every git tool and survives anything git does to history. The
message is the turn's title as the subject, a blank line, the turn's text, and
then trailers that identify it:

```
Explain how locks expire

The user asked: how do the per-file locks expire? ...

The server stores a heartbeat time per lock and ...

Merman-Thread: 4f0c2d7a-...
Merman-Turn: 3
```

For an AI turn the text is the prompt followed by the response text blocks, in
order, with the roles labelled. Tool calls and tool results are not included.
For a manual turn the text is empty unless the user typed a note when closing
it. For a merge turn it names the merged thread. The trailers are a
convenience for `git log --grep`; the thread ref below is what the forge reads.

### The thread ref

Every project a thread touches has a ref `refs/merman/threads/<thread id>`
whose history is independent of the code history (an orphan, like
`refs/notes/*` or git-bug's refs). Its tree has one file, `thread.json`, and
each change to the thread adds a commit to this ref. The ref is identical in
every project of the thread, so any one project's copy is complete; the forge
writes all of them under the same lock it uses for landing.

```json
{
  "version": 1,
  "id": "4f0c2d7a-9f0e-4b2e-8a56-0d6f9d8e2c11",
  "title": "Explain how locks expire",
  "title_auto": true,
  "created_ms": 1766400000000,
  "state": "open",
  "parent": {
    "thread": "b1d3...",
    "turn": 7
  },
  "projects": {
    "merman": {
      "base_branch": "master",
      "base_commit": "9c1e...",
      "added_turn": 1
    },
    "merman-site": {
      "base_branch": "master",
      "base_commit": "02aa...",
      "added_turn": 4
    }
  },
  "turns": [
    {
      "number": 1,
      "kind": "ai",
      "started_ms": 1766400000000,
      "ended_ms": 1766400042000,
      "commits": {"merman": "9c1e..."},
      "messages": [
        {"role": "user", "text": "how do the per-file locks expire?", "time": 1766400000000},
        {"role": "assistant", "text": "The server stores ...", "time": 1766400040000}
      ],
      "build": null
    },
    {
      "number": 2,
      "kind": "ai",
      "started_ms": 1766400100000,
      "ended_ms": 1766400400000,
      "commits": {"merman": "7d2b..."},
      "messages": [
        {"role": "user", "text": "make the expiry configurable", "time": 1766400100000},
        {"role": "assistant", "text": "Added ...", "time": 1766400200000},
        {"role": "system", "text": "The build failed: ...", "time": 1766400260000},
        {"role": "assistant", "text": "Fixed the test ...", "time": 1766400390000}
      ],
      "build": {"passed": true, "errors": []}
    },
    {
      "number": 3,
      "kind": "manual",
      "started_ms": 1766401000000,
      "ended_ms": 1766401300000,
      "commits": {"merman": "a9f0..."},
      "messages": [],
      "build": {
        "passed": false,
        "errors": [{"server": "alligatorus", "source": "merman/src/main.atz", "message": "..."}]
      }
    }
  ],
  "ai_session": "c3e0..."
}
```

Notes on the fields:

- `parent` is null for a root thread. `parent.turn` is the parent's turn the
  thread started from; the thread's branch starts at that turn's commits.
- `projects[*].base_commit` is the commit the thread's branch for that project
  started at. For a project added midway (`added_turn > 1`) it's the parent's
  commit for that project at the time it was added, or main's tip for a root
  thread.
- `turns[*].commits` holds one commit per project *as of the end of the turn*,
  including projects the turn didn't touch, so showing turn N needs no walking.
- `messages` is the discussion, and only that. The AI's tool calls go to the
  existing per-session transcript under `ai/<thread id>` in the store, which is
  a working file and not history.
- `build` is the result of building the thread's marked roots when the turn
  closed: whether every root compiled, and the errors if not (server, source
  and message; locations stay in the language server). Null when the turn
  changed nothing and no build was needed.
- `ai_session` is the claude session id so the conversation resumes across
  forge restarts and halts.

The schema is a Rust type (`Thread`, `Turn`, `TurnBuild`, `TurnError`) in
`api` with serde `deny_unknown_fields`, shared by the forge and the web page.
`version` lets a later forge migrate old refs on read.

### Branches

Each project of a thread has a branch `merman/<thread id>` in its bare
repository, and while the thread is open, a worktree at
`<store>/threads/<thread id>/<project>` checked out on it, exactly as builds
have now. Halting removes the worktrees and keeps the branches; unhalting
recreates them. Merging deletes the branch after the merge commit lands (the
thread ref keeps the turn commits reachable).

### The index

The forge keeps every thread's `Thread` record in memory, keyed by id, with
the time of its last activity (editor writes touch it, as builds are touched
now). On start it lists `refs/merman/threads/*` in every repository and reads
each ref once. The `build` and `build_project` tables go away.

## Lifecycle

### Starting a thread

A thread starts from a place in code: the user browses a project at a
revision, selects an element, and either types a prompt or starts editing.
Either action creates the thread and its first open turn. The revision decides
the parent:

- browsing main (the project view's default) makes a root thread with
  `parent: null` and `base_commit` at main's tip;
- browsing a turn of an existing thread makes a child of that thread at that
  turn, with every project the parent had at that turn, at that turn's
  commits.

The title is automatic until the user renames it: "Change N" with N counting
the threads in the store, replaced by the first prompt, trimmed to one line
and 80 characters, when the thread's first AI turn closes. Renaming sets
`title_auto` to false so a later first prompt doesn't overwrite it.

### Turns

Every edit the user makes through the editor goes into the open turn; the
write hook stages it as today. The open turn closes, becoming a committed turn,
when any of these happen:

- the user sends a prompt (the manual turn closes first, then the AI turn
  opens);
- the user presses "checkpoint", optionally with a note;
- the user merges or halts the thread;
- an AI turn's claude process reports its result.

Closing a turn builds (below) if any project has changes, then commits each
project with changes with the message format above, then appends the turn to
the thread ref. Projects with nothing staged get the previous turn's commit.

An AI turn is a prompt sent to the thread's claude session, as `AiSend` does
now. The workspace's ai code knows nothing about threads; the forge takes part
through the `AiTurns` hooks on the sandbox: `session` names the claude session
to resume, `before_send` runs before a prompt goes out and closes the open
manual turn (and records the session id on the thread the first time), and
`after_result` runs when claude finishes, before the workspace reports it as
waiting. The forge remembers where in the transcript the prompt started, so
the turn's messages are everything from there on, user and assistant only. A
prompt starting with `/` (`/model`, `/compact`, `/cancel`) is a command to the
session, not a turn. When claude finishes, the build runs. If it fails,
`after_result` hands back a prompt listing the errors ("The build failed. Fix
these errors..."), which the workspace sends to claude as the user's next
message, so claude continues and the session stays thinking; the turn stays
open. After `build_retries` failures (in the forge config, default 3) the turn
closes anyway with the failing build recorded, so the user can take over. A
turn that changed nothing closes without building.

### Building

There is no separate test configuration. The thread's workspace already has
build roots: files marked with `Mark::Root`, which the language servers build
whenever they change. Building a turn is flushing the language servers
(`LangFlush`, which waits for every dirty root to compile) and reading the
result: the turn passes when every root compiled with no errors, and a server
that fails to answer counts as an error. The result is the turn's `build` in
the thread ref, with each error's server, source (`FILE#REF`, relative to the
thread's directory) and message. A thread with no roots marked always passes,
and what counts as checked is up to the language server, as it is in the
editor. While the build runs the thread is working on "build" rather than
"ai". The same flush runs on the merged result before a merge lands (stage
4).

### Adding a project

An open thread can add a project at any time. The forge creates the branch at
the parent's current commit for that project (main's tip for a root thread),
adds the worktree, records the project in the thread ref with `added_turn` set
to the open turn, and writes the thread ref into the new repository. Earlier
turns don't list the project in `commits`; showing those turns shows the
project at its `base_commit`.

### Branching from an earlier turn

Opening a thread from turn N of a thread is the same as starting a thread,
with the parent set. There is no restriction on N: a thread can have children
at several turns, and children can be opened from halted or merged threads
(their refs and commits persist). The forge's "parent" link in the child jumps
to the parent at that turn.

### Halting and unhalting

Halting kills the claude session, closes the open turn (a running AI turn is
recorded with what claude said so far, else manual work is committed), removes
the worktrees, and sets `state` to `halted`. It refuses while a project has
unresolved merge conflicts. Unhalting checks the branches out into new
worktrees and sets `state` back to `open`; the claude session resumes by id on
the next prompt. Both are recorded in the ref's history but are not turns.

### Merging

Merging a thread merges its branches into its merge target, which is the
nearest open ancestor thread, or main when there is none (the parent may itself
have been merged or halted since). Steps, all under the land lock:

1. Close the open turn, as for halting, in the thread and in the target
   thread, so the target's commit below includes the target's manual work.
   Refuse (`Busy`) if claude is thinking or a browser client holds a lock, in
   either.
2. For each project of the thread: if the target's commit isn't an ancestor of
   the thread's head, `git merge` the target into the worktree. A conflict
   stops here (`Conflicts`, with the files) and the merge is left in progress
   for the user or claude to resolve; the next turn to close concludes it,
   since a turn refuses to close while conflict files remain and otherwise
   commits the resolved index. The target's commit for a project the target
   thread doesn't have is the thread's own base, so there is nothing to
   merge.
3. Build the merged result, in the thread's workspace (started if it isn't
   running): after step 2 the thread's tree is the combination, and it is
   the tree the merge commit below carries. When nothing needed merging the
   last turn already built this tree, and the flush compiles nothing; nothing
   having changed since a turn whose build failed is a failure too. The merges from step 2 and the build become a merge turn on
   the thread; a failed build returns `BuildFailed` with the errors and
   leaves the thread open, so the fix is just another turn.
4. Create a no-ff merge commit for each project whose head differs from the
   target. The merge commit's message is the thread's title and the trailers;
   the discussion is already in the turn commits it brings in. For main,
   update the branch with compare-and-swap, as landing did, and report a race
   rather than retrying. For a target thread, fast-forward its worktree to
   the merge commit, which is why its turn closed in step 1; a project the
   target didn't have is added to it at the thread's head (its workspace is
   restarted so the project is writable), and the whole merge is a merge
   turn on the target.
5. Set `state` to `merged`, remove the worktrees and delete the branches.

## Status

The thread's status for the listing is derived, not stored:

- **waiting on you**: open, with no running work; or halted.
- **working**: open, with claude running, a build running, or a merge in
  progress. The substate (`ai`, `build`, `merge`) is shown as the spinner's
  tooltip and in the thread panel.

`ForgeEvent::Changed` on `forge:/threads/<id>` fires on every status change,
and `forge:/project/<name>/threads` whenever a thread involving the project
changes, so lists update without polling.

## AI sessions

Each thread has one claude session, as each build does now, with the same
sandbox, api token and system prompt, with the prompt rewritten for threads: it
explains that work is committed by the forge at the end of each turn, that
the roots are built automatically, and that the AI shouldn't commit itself. The `git`
hint for bringing a project up to date is dropped because the forge does that
as part of merging. The session id is kept on the thread and resumed whenever
the workspace starts the session again, so the conversation survives forge
restarts and halts; the workspace's clear and resume requests are refused, and
the ai panel hides their buttons (`RespStart.single_session`). When a turn is
recorded the forge appends a system message to the transcript ("Turn 3
recorded: merman 7d2b...") so the chat shows where turns end.

When a child thread is created from a parent that has a session, the child
records it as `ai_fork`, and its own session is forked from it on the child's
first prompt (`claude --resume <parent> --fork-session --session-id <new>`),
so a conversation that started as "how does this work" can be branched into
"ok, change it" without repeating the context. Forking from a specific turn
isn't possible with claude's sessions, so a child opened from an earlier turn
gets the parent's conversation up to the present; the thread ref records
which turn the code came from. Should claude ignore the requested id and
report another in its init message, the workspace takes that one as the
session's id, so the thread records what can actually be resumed.

## UX

### Project view

The global Builds view goes away, and with it the root menu: the page opens on
the projects. The project view (`forge:/project/<name>`) lists the project's
branches as now, and below that the project's threads: open and halted first,
by recency, newest first. Each row shows the title, the age, the spinner when
working, and the other projects in the thread. Merged threads are collapsed
behind a "merged threads" row (`forge:/merged/<name>`) since they grow without
bound.

Selecting the main branch or a turn of a thread opens the tree browser at that
revision. Selecting an element in a file and acting on it (prompt or edit)
starts a thread as described above; in a thread's own turn view the same
actions make a child thread, and in the thread's current code they're just the
next turn.

### Thread panel

`forge:/thread/<id>` is a menu panel with:

- the title, editable;
- **AI**: the chat for the thread's claude session, which is the whole
  conversation across turns with a marker where each turn was recorded, plus
  the live tool calls;
- **Code**: the workspace on the thread's worktrees, read only while a turn is
  running (lock-aware, as now);
- **Diff**: the thread's changes against its merge target, per project (the
  merge base of the target and the thread's head, up to the head; a merged
  thread shows its base to its last turn), using `merman-tool show` as the
  textconv so syntax files read as JSON. A turn has its own Diff, of that turn
  alone;
- **Turns**: the list of turns; selecting one opens the code as of that turn,
  read only, and offers "new thread from here";
- **Parent**: jumps to the parent thread at the turn this one started from, or
  to the project view for a root thread;
- toolbar: checkpoint, rename, add project, merge and halt while open; rename
  and unhalt while halted; rename once merged.

## Api

Forge api, replacing the `Build*` requests:

```
ThreadList(ReqThreadList { project }) => RespThreadList { threads: Vec<ThreadInfo> }
ThreadInfo(ReqThreadInfo { id }) => RespThreadInfo { dir, projects: Vec<ThreadProjectState>, thread: Thread, working: Option<String> }
ThreadCreate(ReqThreadCreate { base: ThreadBase }) => RespThreadCreate { id }
ThreadAddProject(ReqThreadAddProject { id, project, base_branch }) => RespThreadAddProject {}
ThreadRename(ReqThreadRename { id, title }) => RespThreadRename {}
ThreadCheckpoint(ReqThreadCheckpoint { id, note }) => RespThreadCheckpoint { turn: Option<u64> }
ThreadHalt(ReqThreadHalt { id, halt: bool }) => RespThreadHalt {}
ThreadMerge(ReqThreadMerge { id }) => RespThreadMerge (Merged { merged } | Busy | Merging { project } | NotUpdated { project } | Raced { merged, project })
ThreadDiff(ReqThreadDiff { id, turn: Option<u64> }) => RespThreadDiff { projects: Vec<ProjectDiff> }
```

`ThreadBase` is either `Main { project, branch }` for a root thread or
`Turn { thread, turn }` for a child. `ThreadInfo` is the listing row: id,
title, state, projects, turn count, last activity and `working` (the substate
when the thread is busy, otherwise null). `ThreadHalt` and `ThreadDiff` come
with stages 4 and 3.

`TreeList` and `BlobRead` take a thread turn as the `rev`
(`"thread:<id>:<turn>"`, turn 0 being the start) so the browser can show turn
N without the client resolving commits; the forge resolves it from the
thread's record. The editor api under `/thread/<id>/` is the existing
workspace api unchanged; `AiSend` closes the open manual turn before sending,
and the workspace's `Event::Ai` stream is what the AI child shows live. The
`AiClear`, `AiSessions` and `AiResume` requests are dropped from the forge
workspace, since a thread has exactly one session.

## What this replaces

- `forge/src/builds.rs`, the `build*` tables, `BuildCreate`/`BuildLand`, the
  compose panel in `web/src/forge.rs`, and the Builds menu. The project pick
  stays, for adding a project to a thread.
- The `forge/<id>` branch naming becomes `merman/<id>`; existing builds are
  imported on first start as root threads with one manual turn covering
  whatever is on the branch, so nothing is lost. The import reads the old
  tables before the database migrates to the schema without them.
- Landing's refusals (`Unstaged`, `Merging`, `NotUpdated`) become steps of the
  merge, with the up-to-date merge done automatically rather than refused.

Kept as is: the store layout for repositories, the structural merge driver,
the editor server and its locks, auth, `merman-tool`, and the sandbox.

## Open questions

- Whether "checkpoint" should also be triggered by inactivity (say, ten minutes
  without an edit) so manual work gets committed without the user remembering.
  Easy to add later; left out to start.
- Build errors in the thread ref grow it when a turn fails badly. Keep the
  first hundred or so per turn.
- Forked AI sessions share a transcript file prefix with the parent; the
  transcript directory per thread handles this, but verify the sandbox's
  claude config directory survives a fork.
- Merging into a parent thread builds the merged projects together, but not
  with the parent's other projects: a child that only has `a` can't see that
  its change breaks the parent's `b`. The parent's next turn builds that.
- A thread's merge target changing underneath it (the parent merges first) is
  handled by resolving the target at merge time, but the Diff child shows the
  diff against whatever the target is now, which can jump. Acceptable.

## Stages

1. `api`: thread types and requests; `forge`: thread refs read and write,
   the index rebuilt from refs, thread create and manual turns with
   checkpoint, adding a project, import of existing builds, and merging a root
   thread into main as the land step does now (the general merge is stage 4).
   Web: project view lists threads, thread panel with Code, Turns and Parent,
   the compose and build panels removed.
2. AI turns: the session per thread, closing the manual turn on send, closing
   the AI turn on result, discussion into the ref and commit messages. Web: AI
   child with turn boundaries.
3. Building: flushing the language servers at turn close, the retry loop,
   errors in the ref, status events and the spinner.
4. Merge into the nearest open ancestor with the merged result built first,
   halt and unhalt, diff per thread and per turn, parent navigation to the
   turn, session forking.
