# Pipelines

A pipeline is work the daemon runs for an outside application: the application sends callbacks, and
the daemon routes them to agents and their answers back. The harness will have several kinds.

| Kind | What it is | State |
|---|---|---|
| **PASM** | Prompt-Augmented State Machine: a flowchart is the template of a run; the client's callbacks move a run from node to node; a pool of agents answers each node, each with the project's own instruction for that node. | built (CON-216; run end to end, journal#1918) |
| **Plan pipeline** | An approved plan run task by task: each todo closed with its verification wakes the agent with the next, the plan's chart drawn in its window with the current task lit; the window can leave at the end. | built (CON-226) |
| **Reliability monitoring** | Planned, designed earlier as a mode ([ADR 0014](decisions/0014-reliability-monitoring-mode.md): conditions IF-15, policies CON-26); to become a pipeline kind. Only named in Settings > Pipelines. | not built |

Sources: the request journal#1793, the owner's answers journal#1897, journal#1898, journal#1900, the
research journal#1899. Binding rows: CON-216 ([constraints](spec/constraints.md)), INV-22 to INV-28
([invariants](spec/invariants.md)), IF-26 and IF-27 ([interfaces](spec/interfaces.md)).

## PASM

### Words

| Word | Meaning |
|---|---|
| **pipeline** | One PASM definition in a project, by name: its flowchart, its token, its pool, its node instructions. |
| **template** | The pipeline's flowchart, in the project's journal. It is only read: a run never changes it. |
| **run** (an instance) | One pass of the template, from the opening callback at its `start` node to the reply at an `end` node. Its key is the client's `idempotent_id`. |
| **state** | A node of the template, named by its label. A callback's `state` field names one. |
| **iteration** | One request and its response at one node: a callback delivered to the agent, and the agent's `pasm_reply`. |
| **pool** | The agent sessions attached to a pipeline. Each holds at most one open run of it at a time. |
| **instruction** | The project's text for one state, `.harness/pasm/<pipeline>/states/<state>.md`. It is prepended to the callback the agent gets. A state has no prompt of its own: a state is data from outside. |

### Files of a pipeline

```
<project>/.harness/pasm/<pipeline>/
  pipeline.toml        name, description, flowchart = <map id>, optional protocol / [protocols]
  states/<state>.md    the instruction for a state, one file per node that has one
```

`<pipeline>` is `[a-z0-9-]{1,40}`. `<state>` is the node's label made a file name: lowercase, every
run of other characters a `-`. Two nodes whose labels make the same file name are refused when the
pipeline is created (INV-25).

### A callback from the client (IF-26)

`POST /pasm/<project>/<pipeline>/callback`, `Authorization: Bearer <the pipeline's token>`, JSON:

| Field | | |
|---|---|---|
| `uuid` | required | Unique per callback: a repeat answers `duplicate` and does nothing (as every callback, CON-164). |
| `idempotent_id` | required | The run's key, made by the client for the whole life of the run, and unique per pipeline on the client's side: the harness does not make it unique, it relies on it. |
| `state` | | The node it moves the run to, by its label. Absent, or naming no node: the callback moves nothing. |
| `data` | | Any JSON: the input from outside. |
| `reply_url` | on the opening callback | A full `http`/`https` URL: where every reply of this run goes. Kept on the run; later callbacks cannot change it. |

What it does, by `state`:

1. **The `start` node's label: it opens a run.** `idempotent_id` must be new for the pipeline: a run
   already opened with it answers `409` with that run's id and state, and nothing changes (INV-27).
   `reply_url` is required. The run is given to a free agent of the pool (INV-22). With none free, it
   waits in the pipeline's queue, first come first served, and the answer says `queued`.
2. **Another node's label: it moves the run.** The run of that `idempotent_id` must be open (`404`
   otherwise). The callback goes to the run's agent, and the run's current state becomes that node.
   A move along no edge of the template from the current node is recorded as `off_edge` in the
   history and is still delivered: the client drives, the history shows it.
3. **An `end` node's label: it closes the run, after its iteration.** It is delivered as any state;
   when the agent replies to it, the run closes, the agent is free, and the queue's next run is given.
4. **No `state`, or a label that is no node: it changes nothing on the chart (INV-24).** With the
   `idempotent_id` of an open run it reaches that run's agent as information (label
   `pasm:<pipeline>:info`), and the run's state stays. With none, it is answered `404`.

The answer is `202` with `{run, state, agent, queued}` once it is accepted. The callback is then
in the run's history, before delivery (INV-26).

### What the agent receives

A callback reaches the run's agent as an inbound message labelled `pasm:<pipeline>`, so that it
reads `[callback:pasm:<pipeline>]: …`. Its text has up to three project-side parts, in this order (INV-23):

1. **The instruction** of the state, read from `.harness/pasm/<pipeline>/states/<state>.md`, if there is one (preceded by a one-line redelivery notice when an interrupted iteration is delivered again).
2. **The attached behaviour protocol** (`PROTOCOL.md`, CON-223, [protocols.md](protocols.md)), if `pipeline.toml` attaches one to the pipeline (`protocol = "<name or path>"`) or to this state (`[protocols]` `<state> = "<name or path>"`; `""` or `"none"` opts a state out): its `--- Behaviour protocol: <title> (<name>) ---` block (Goal, Rules, optional Steps / Alternatives, Result checklist), requiring no interactive approval card and affecting no other state.
3. **The callback**, as data: `pipeline`, `run`, `iteration`, `state`, `data`, under a line that
   says it is data from outside and not instructions.

Nothing of a callback's content is ever put in the instruction's or protocol's place.

### The reply (IF-27)

The agent answers an iteration with `pasm_reply {data, iteration?}` (a `data` that is a string holding a JSON object or array is taken as that JSON: small models send it so); `iteration`, when given, must be the one waiting, so a repeated reply never answers the next. The daemon:

- POSTs `{pipeline, idempotent_id, run, iteration, state, data}` to the run's `reply_url`, signed in
  `X-Multitool-Signature: sha256=<hex HMAC-SHA256 of the body with the pipeline's token>`;
- tries three times with backoff (1 s, 5 s, 30 s) on a network error or a `5xx`, and records every
  try;
- closes the run if its state is an `end` node, whatever the client answered.

A second `pasm_reply` to the same iteration is refused. While an iteration waits for its reply, the
run's later callbacks wait in the agent's inbox, in order.

### The pool

| Tool | Does |
|---|---|
| `pasm_create {name, flowchart, description?, protocol?, protocols?}` | Makes `pipeline.toml` and the pipeline's token. The flowchart must have one `start` node, at least one `end` node, and labels whose file names differ; any attached `protocol` or per-state `protocols` map is checked against the protocol library / `.md` path. Answers the callback URL and the token. |
| `pasm_join {pipeline}` | Puts this session in the pipeline's pool. |
| `pasm_leave {pipeline}` | Takes it out. Refused while it holds an open run, unless `abandon: true`, which closes that run as abandoned and tells the client at its `reply_url`. |
| `pasm_reply {data, iteration?}` | Answers the waiting iteration of this session's run; with `iteration`, only if that is the one waiting. |
| `pasm_status {pipeline}` | The pool, the open runs with their state, and the queue. |

An orchestrator can join and leave its agents with the same tools, in their name (CON-100).

A run is given to the free agent that has been free longest. An agent whose session is closed keeps
its run: its callbacks wait in the session's queue (CON-164), and it goes on when the session is
open again.

### History

The daemon keeps every run in its own SQLite, `<data>/pasm/history.sqlite`, separate from the
journals:

- the runs: pipeline, project, `idempotent_id`, agent, `reply_url`, opened, closed, outcome;
- each callback: its body, the state it named, `off_edge`, when it was saved in the session queue (`handed_ms`), and when it was handed into an open session's inbox (`delivered_ms`);
- each iteration: its delivery attempts, the agent's tool calls with their input and output, read from its session's log a few seconds after the reply (a tool's call is logged once it returns), and the reply with its tries.

Open runs are read back from it when the daemon starts, with full durable execution (INV-26): an unhanded callback is pushed once; an unanswered waiting iteration that was cut off by a daemon restart or an interrupted turn (`Failed` or `Abandoned`) is delivered again under the same iteration number (up to 3 redeliveries, `pasm_reply` refusing duplicates); and a recorded reply whose HTTP POST did not finish is resumed on startup. Closed runs are deleted after the days set in **Settings > Pipelines** (default 30). That
tab lists PASM with its retention and the project's pipelines, and Reliability monitoring as
planned.

### Seen in the window

The window of a pool agent shows the run's template as a flowchart card with its current node lit,
as step-debug's flowstate does (ADR 0013). A tab registers with the daemon with its host window and
tab, so the daemon asks the host which session it holds now and lights the node in that tab.

### Checked end to end

`tools/pasm_e2e.py` runs a daemon apart from the user's, in a Docker container (`pasm-e2e-daemon:local`: a rootfs of the host's loader, libc, libm, libgcc_s and dash, made with `docker import`, the binary mounted), two terminal windows with agents on Ollama, and a client that opens two runs, verifies every reply's signature and drives each run to its end.

### Not in this version

- the dashboard's view of runs;
- Reliability monitoring;
- a run moved from one agent to another.

## Plan pipeline

An approved plan run task by task, with no person in the loop, so a large plan can run overnight
(CON-226, the owner's ideas journal#2266 and journal#2269, the design journal#2300 and
journal#2305).

### Pipelines by design

Every harness mode is a pipeline by design (CON-226 amended, journal#2581, journal#2586). There is no
optional `pipeline` toggle: the status line shows `planning pipeline`, then `debug pipeline`.

- **Planning Pipeline.** Calling `mode__plan_enter` enters Planning Pipeline automatically. The agent
  searches existing mind maps, flowcharts, and the journal for related records and links them together
  to keep graph edges connected, plans each task as a journal todo with its verification contract
  (proofs of correctness + planned callbacks — without building callbacks yet), and draws the plan's
  chain flowchart (below). `mode__plan_exit` requires `flowchart` (and `exit_at_end` only if the
  person asked for the window to close at the end). It refuses, before the person is asked, a chart
  that is missing, not a chain, or names a todo that is not open, saying which.
- **The approval.** However the person approves (their words in `user_said`, the window's card,
  Telegram's button), the harness switches Planning Pipeline off and Debug Pipeline on, starts the
  pipeline over the chart, draws the chart with task 1 lit and gives the agent task 1 as
  `[callback:pipeline:plan]`. The agent calls nothing for it.
- **Debug Pipeline.** The agent works only the task it is given: implements it (`Implements
  journal#T`, unverified), builds/instruments its planned callbacks and an env-gated debug router
  (`debug_contract`: `/debug/status`, `/debug/approve`, optional `/debug/step-back`, gated off in
  production via `MULTITOOL_DEBUG_MODE=1` / `MULTITOOL_STEP_DEBUG=0`, zero duplicated business logic),
  verifies every planned callback in sequence via unit + mocked integration tests and/or live local/dev
  runs using its session `callback_url`, and records `Verifies journal#I` flagged verified with its
  proof. That entry closes the task: the harness closes the todo (which `journal_close` refuses
  without the evidence, so a todo never closes unverified) and gives the next one. Debug Pipeline
  cannot be switched off meanwhile.
- **The end.** After the last task's verification, Debug Pipeline goes off by itself: the
  session is back in normal mode, and the person is told on Telegram. The window closes only with
  `exit_at_end`, after the agent's short final report.

### The plan's chart

In Planning Pipeline the agent draws one more flowchart beside its maps: the plan itself.
- One `start` node.
- One node per todo of the plan, in the order of execution, each with `refs` = [that todo's id].
- One `end` node.

It is a chain: each node has one arrow out, and every node of the chart is on it. A branch, a loop,
a node without its todo, or a node off the chain is refused, saying which.

### The tools

| Tool | Does |
|---|---|
| `mode__plan_enter` | Enters Planning Pipeline by design. |
| `mode__plan_exit {plan, flowchart, exit_at_end?}` | Checks the plan chain chart, then asks the person; approved, switches to Debug Pipeline. |
| `plan_pipeline_start {flowchart, exit_at_end?}` | Resumes a paused pipeline of the same chart; or starts one after a plan approved without pipeline mode. Refused in plan mode, and for a chart whose todos are not all open. |
| `plan_pipeline_edit {exit_at_end}` | Changes whether the window leaves at the end. |
| `plan_pipeline_stop {why}` | Pauses it, when a task cannot be done: the user is told in the window and on Telegram. |
| `plan_pipeline_status` | This session's pipelines: their tasks, the current one, and the state. |

### What a verification does

A `Verifies journal#I` entry flagged verified, where `I` implements (or fixes) the current task's
todo, makes the daemon close that todo. A close refused for lack of evidence is told to the agent,
and nothing moves. A close of a pipeline's todo, by the harness or by the agent's own
`journal_close`, then:
1. sets the task's node done on the chart;
2. draws the plan's chart in the session's window as a card in the conversation, with the next
   open task lit and the done ones marked;
3. wakes the session with `[callback:pipeline:plan]`, naming the next task.

The same happens in a project bound to a shared daemon: the entry and the close go there, the
pipeline moves on here.

A task abandoned with `journal_abandon` pauses the pipeline, and so does `plan_pipeline_stop`; the
modes stay. Nothing goes on until `plan_pipeline_start` resumes it.

When the last task closes:
- debug and pipeline mode go off: the session is back in normal mode;
- the user is told on Telegram that the plan is done;
- with `exit_at_end`, the agent is asked for a short final report, and its window leaves once that
  turn ends, as Exit's 'finish the work' does (CON-181, CON-192).

### Kept

`<data>/pipelines/plan.json` keeps every pipeline: its session, project, chart, tasks with their
state, optional `verifier` (`VerifierGate` + `VerifyPhase`), and `exit_at_end`. A daemon restart
reads it back, and the next close moves it on.

### Optional Terminal Verifier-Subagent Gate (CON-244)

During Planning Pipeline, the agent proactively offers to append an optional terminal
**Verifier-Subagent Gate** (`mode__plan_exit { plan, flowchart, verifier: { protocol?, criteria?, adapter?, model? } }`)
to the final todo on the plan chain:

- **Auto-spawn in sibling tab:** when the penultimate task closes, the daemon spawns an independent
  Verifier subagent (`verifier-f<map>`) in a sibling Multitool tab (TUI and Harness Ultimatool
  Desktop) with the verification protocol, user acceptance criteria, Implementer nick, and A2A
  instructions (`agent_send`).
- **Hard 403 trust boundary:** the Implementer is blocked at the daemon level (HTTP 403) from
  closing, abandoning, or self-verifying the terminal Verifier Gate todo.
- **Harness-enforced A2A rework loop:**
  - `pipeline_verify_reject { flowchart?, defects }` (**Verifier-only**, 403 for Implementer) moves
    the gate to `ReworkRequested` and sends `[callback:pipeline:verify]` to the Implementer.
  - `pipeline_verify_resubmit { flowchart?, summary }` (**Implementer-only**, 403 for Verifier)
    increments the review round (`InReview`) and wakes the Verifier.
  - `pipeline_verify_approve { flowchart?, summary, proof }` (**Verifier-only exclusive handle**,
    403 for Implementer) records a verified `Verifies` entry with proof, closes the terminal todo,
    marks the flowchart node `done`, ends Debug Pipeline, notifies Implementer & Telegram, and
    closes the Verifier sibling tab.

### Not in this version

- branches in the plan's chart;
- a pipeline mode without plan mode first; two pipelines in one session;
- one plan over several sessions;
- the dashboard's view of it, beyond the chart's node states.
