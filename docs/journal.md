# Project journal

The journal is a project's record of why it is the way it is: its decisions, findings and work items, kept across sessions and agents. It is also the project's changelog, and the plan an agent works from.

## What it is

Each project has one journal (CON-22). A project is its repository remote, or its folder when it has none, so every checkout of a repository shares the same journal.

The harness's daemon keeps the journals, in the OS's data directory under `journals/` (CON-20). A folder that is no git repository keeps its journal at `~/.harness/projects/<name>-<hex>/journal.db` instead (MULTITOOL_HOME when set; CON-197); a harness run on a data dir of its own, a test's, keeps those under that data dir's `home/`. An agent reaches its project's journal only through the journal tools; a journal tool works on that project's journal only. The browser build implements the same interface over browser storage.

An entry is a short note, up to 20,000 characters, with:

- a **category**: what kind of entry it is, such as `decision`, `finding`, `bug`, `lesson`, `update`, `verification`;
- **tags**: the words it is found by again;
- **flags**: what is open about it and how far to trust it (below);
- a **salience**: how long it is kept;
- optionally a **feature**, what **blocks** it, and its **proof**.

## How it works

### Flags

An entry carries any number of flags (CON-21). Some are work items that stay open until closed; the others are marks.

| Flag | Meaning |
|---|---|
| `todo` | something to do |
| `question` | something to find out |
| `wait-for-decision` | a choice only its decider, usually the user, makes; the work that depends on it waits (CON-178) |
| `problem` | an unresolved problem |
| `unverified` | a hypothesis or an implementation not yet checked |
| `specification`, `constraint` | how something must behave, a rule or a limit; binding |
| `invariant`, `principle` | binding, mirrored to `docs/spec/invariants.md` and `docs/spec/principles.md` with their doc id (CON-115) |
| `research` | the result of a research or an analysis, with its sources; not open work (CON-179) |
| `finding` | the entry records something learned and not obvious, whatever its category: a decision, an update, a bug or a verification can carry it; an entry of category `finding` gets it by itself; not open work (CON-202) |
| `important`, `idea`, `concept`, `comment` | keep in view, or thinking that does not bind |
| `verified` | the check passed, with its proof |
| `deprecated` | no longer true: history only |

CON-21 also lists `bugreport`, `reminder` and `disputed` among the work items.

### Salience

Salience is retention. `high` is kept for good, `medium` (the default) for a year, `low` for 90 days. An entry with an open work item or an `important` mark stays until that is closed or removed.

### Links

Every `journal#N` in an entry's text links the two entries, and both show the link. The verb just before it sets the kind:

| Written | Link |
|---|---|
| "Implements journal#N" | implements |
| "Verifies journal#N" | verifies |
| "Fixes journal#N" | fixes |
| "Replaces journal#N" (also supersedes, corrects, reverses) | replaces |
| anything else | cites |

`journal_link` links two entries whose text does not mention each other, as `cites`, `replaces` or `fixes`. A link never changes a flag: an entry that is replaced is marked `deprecated` by hand.

### Branches

A feature or a fix runs as a branch, from a todo to its evidence:

1. a `todo` with its test protocol: what to test, the regressions, how, under which conditions, what evidence proves it;
2. an `update` flagged `unverified`: "Implements journal#T", with how to verify it;
3. a `verification` flagged `verified`: "Verifies journal#I", with its `proof`;
4. `journal_close` on the todo.

Only Implements, Verifies and Fixes links make an entry part of a branch; it belongs to its nearest todo. A bug is a branch too: a `bug` flagged `todo`, then "Fixes journal#B", then its verification.

### Evidence first

A journal is evidence-first unless a project turns it off (CON-101). A verification must point at a proof: in words with `proof` (a test's name, a command and its result, a commit, a URL), or as a file with `proof_file`.

A proof file is kept in the project's `.harness/proofs/`. A todo closes only on a verified entry in its branch, and only when nothing blocks it.

### Blocking

`blocked_by` says an entry cannot close until another has. Closing the blocker answers with `released`: the entries it set free. A blocker that is abandoned leaves its waiters under `blocker_dropped` in the agenda, to be re-read.

### The graph

`journal_search` and `journal_get` answer each entry with its graph: the entries linked to it, each as its id, a title of at most 80 characters and the link that reaches it (CON-118).

They follow links out to `depth` hops, 2 by default, nearest first. An answer holds at most `search_max_linked` linked entries (100 by default, 0 for no paging); `offset` reads the next page. Search is lexical: there is no model and no search by meaning (CON-119). What stands in for meaning is the agent's own: `journal_search` takes `also`, 2 to 6 other wordings of the query (synonyms, the technical terms, the files and components involved, the English form of a question in another language), each searched and the lists fused by weighted RRF, the query counting 1.5 (CON-227).

Search runs in two stages. First the entry points, by words. Then the graph from them: the written links, and after them, marked `derived`, up to 3 `mentions` per hit, the entries that name the same rare subject (a file path under the project's folders, a spec id such as CON-118, a commit hash; rare means at most 1% of entries name it, so a file every other entry names links nothing).

A write is answered with what it may touch: `journal_add`, `mindmap_new`, `flowchart_new` and their `_add` give `possibly_related`, at most 5 entries by rare subject and by words, never one already linked or deprecated. Link those that are. In plan mode, `mode__plan_exit` refuses a plan that points at nothing older than itself (CON-227 S5; see [Modes](modes.md#plan-mode)).

`multitool search bench` measures search on a set of queries over the exported graph (`tools/search-bench`): recall@10, MRR@10, and reach (the answer is a hit or linked from one). Measured 2026-12-08, 58 queries over 2339 entries:

| | recall@10 | MRR@10 | reach |
|---|---|---|---|
| the query alone | 0.448 | 0.305 | 0.603 |
| with `also` | 0.776 | 0.479 | 0.862 |
| with `also`, Russian queries | 0.773 | 0.413 | 0.864 (0.182 alone) |

The derived mentions change none of these: the set's answers name few rare subjects.

Mind maps and flowcharts join the same graph: their nodes point at the entries they rest on ([Maps](maps.md#refs-to-the-journal)).

## Using it

| Tool | For |
|---|---|
| `journal_add` | one decision, finding or update, with the why; `blocked_by`, `proof`, `proof_file` as needed; answered with `possibly_related` |
| `journal_search` | earlier entries by words and the agent's `also` wordings, with their linked entries and derived mentions |
| `journal_get` | one entry in full, with its flags, blockers and links |
| `journal_list` | entries newest first, by category, tags, flags, feature, open or closed |
| `journal_agenda` | what is open, on a fresh context: work that can be taken now, `blocked`, `blocker_dropped` |
| `journal_tags` | the tag vocabulary and categories, most used first |
| `journal_mark` | set or remove flags, or set or lift a block |
| `journal_close` | close an entry's open work items, saying how |
| `journal_abandon` | close a todo whose work was dropped, saying why |
| `journal_reopen` | reopen closed work items |
| `journal_branch` | an entry's branch: its todo, implementation, evidence, and how it stands |
| `journal_link` | link two entries whose text does not mention each other |

Each tool is described in [Tools and modes](tools.md#the-journal). On an agent backend such as Claude Code they are `mcp__harness__journal_add` and so on.

When and how an agent writes to the journal is set by [the agent workflow](agent-workflow.md#2-every-session): rows W-10 to W-18 for every session, W-20 to W-24 for specs, W-40 to W-47 for building and proving.

### In the terminal UI

Each journal tool's result is a JOURNAL card in the transcript. Writes to memory need no permission prompt.

The system prompt carries the project's specifications and constraints from the journal, and the titles of its maps. In a project with `docs/`, the agent is told which file to update after each write, and `multitool docs check` compares the docs with the journal ([the TUI](tui.md#setting-up-a-project)).

A `#N` ref on a mind map or flowchart opens the entry as a ticket beside the map ([Tickets](maps.md#tickets)).

## Settings

**Settings > Journal** sends the window's project's todos to an external issue tracker through the daemon ([ADR 0028](decisions/0028-journal-todos-as-tracker-issues.md), CON-139 to CON-143):

- a todo opens an issue (`pending`), titled by its first line;
- an entry linked to it comments on that issue, and an `Implements` / `unverified` entry also transitions it to `in_progress`;
- marking a todo `problem`/`disputed` or `blocked_by` transitions it to `blocked`;
- closing the todo closes the issue (`done`); abandoning closes it as not planned (`failed`); reopening reopens it (`pending`).

It is per project and off until turned on (CON-139, CON-142). Four trackers are implemented behind one daemon interface (`IssueTracker`), while GitLab remains stubbed as not available yet:

- **GitHub (`gh` CLI, CON-141):** connected only via unmodified `gh auth login` with `GH_CONFIG_DIR` named on every call (`multitool journal issues connect` or `gh-dir <path>`). On a public repository, turning sending on asks once (`on --public`).
- **ClickUp (API v2):** `multitool journal issues tracker clickup`, `place <list_id>`, `token <API_TOKEN>` (or `token --env CLICKUP_TOKEN`), `on`.
- **Asana (API 1.0):** `multitool journal issues tracker asana`, `place <project_gid>`, `token <PAT>` (or `token --env ASANA_TOKEN`), `on`.
- **Atlassian Jira Cloud (API v3):** `multitool journal issues tracker jira`, `url <https://site.atlassian.net>`, `email <you@example.com>`, `place <PROJECT_KEY>`, `token <API_TOKEN>` (or `token --env JIRA_TOKEN`), `on`.

API tokens are stored with `0600` permissions in `<data dir>/journal-trackers/<project>/token` (never in `settings.json` or the git repository) and are masked in **Settings > Journal** and CLI output. Explicit status transitions can also be queued with `multitool journal issues set-status <id> <pending|in_progress|blocked|done|failed> [note]`.

A journal write never waits on the tracker: the daemon queues the work and retries it with backoff, and keeps a todo-to-issue map (`issues.json`) so nothing is sent twice. `multitool journal issues status` shows the current state from the command line.

### Storage backends (CON-231)

By default, every project's journal, mind maps and flowcharts live in the built-in SQLite store (`crates/memory-journal`) with zero setup. A project can switch its storage backend in **Settings > Journal** or `.harness/journal.toml` to a compiled adapter kept globally in `~/.harness/journal-adapters/<name>/` (`$MULTITOOL_HOME/journal-adapters/<name>/` when set):

- `multitool journal adapter new <name> [--template custom|postgres|neo4j]` scaffolds a Rust adapter crate against `<data_dir>/sdk/harness-journal`;
- `multitool journal adapter build <name>` compiles `target/release/<name>` (scripts `#!` are refused);
- **Settings > Journal** displays each adapter's SHA-256 trust standing (`approved`, `unapproved`, `changed`), lets the user approve it with `a`, edits all connection fields (`Storage adapter`, `URL`, `Database`, `User`, and masked `Password`, keeping secrets in `0600` `<data_dir>/daemon/journal_secrets.json` and non-secret settings in `.harness/journal.toml`), and offers **`[ Migrate all data & switch ]`** (`m`), which streams the entire existing journal, mind maps, flowcharts and cross-map links onto the chosen adapter off the UI thread (`POST /journal/migrate`, CON-132), switches `.harness/journal.toml` and open tabs/dashboards immediately, and leaves the old store intact;
- **Startup environment override:** launching `MULTITOOL_JOURNAL_ADAPTER=<sqlite|name> multitool` (with optional `MULTITOOL_JOURNAL_URL`, `MULTITOOL_JOURNAL_DATABASE`, `MULTITOOL_JOURNAL_USER`, `MULTITOOL_JOURNAL_PASSWORD`) forwards that project override on `/register` to the local daemon in memory (as `MULTITOOL_DAEMON_URL` does for a shared daemon) and applies directly to CLI commands, without mutating `.harness/journal.toml`;
- `multitool journal migrate --to <sqlite|name>` performs the same lossless exact-ID migration (`SQLite ↔ PostgreSQL ↔ Neo4j 5 ↔ SQLite`) from the command line.

Two external adapters ship ready to build:
- **PostgreSQL (`--template postgres`)**: pure-Rust wire-protocol client (`postgres`), normalized project-isolated tables, and `tsvector`/GIN + token search fused across `query` and `also` by weighted RRF.
- **Neo4j 5 (`--template neo4j`)**: native Cypher property graph over `/db/<database>/tx/commit` (`:Entry`, `:Flag`, `:Subject`, `:Map`, `:MapNode` and typed graph relationships), native Lucene BM25 fulltext search (`db.index.fulltext.queryNodes`) fused across `query` and `also` by weighted RRF, and native Cypher multi-hop graph traversal (with zero bundled or downloaded embedding models, CON-119, CON-227).

## Limits and status

- One journal per project; every checkout of a repository shares it.
- Search is lexical only (CON-119).
- An entry is at most 20,000 characters.
- Only GitHub is implemented as an issue tracker.

## Specs and decisions

- CON-20, CON-21, CON-22: the journal, its flags, one per project
- CON-101: evidence first
- CON-115: `invariant` and `principle` flags
- CON-118, CON-119: the graph in answers, lexical search
- CON-227: `also`, derived mentions, `possibly_related`, no island plans, the search bench
- CON-178, CON-179: `wait-for-decision` and `research`
- CON-202: `finding` on any entry
- CON-139 to CON-143: journal todos as GitHub issues
- CON-231, IF-28: pluggable journal, mind map and flowchart storage adapters (`sqlite`, `postgres`, `neo4j`, custom `~/.harness/journal-adapters/`) and lossless migration
- [ADR 0017](decisions/0017-docs-mirror-memory.md): the docs mirror the journal
- [ADR 0028](decisions/0028-journal-todos-as-tracker-issues.md): journal todos as tracker issues
- [Agent workflow](agent-workflow.md): W-10 to W-47
