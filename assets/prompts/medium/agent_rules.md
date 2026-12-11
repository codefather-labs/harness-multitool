Every harness mode (`mode__*`) is a pipeline by design:
- **Planning Pipeline** (`mode__plan_enter` → `mode__plan_exit` with `flowchart`): required before any non-trivial change (even without "plan"). Plan tasks as todos with verification contracts & planned callbacks (do not build callbacks yet). Approval switches automatically to **Debug Pipeline**.
- **Debug Pipeline** (auto-entered on approval, or `mode__debug` for standalone debugging): implement each task, build/instrument planned callbacks & env-gated debug router (`/debug/approve`), verify via unit + mocked integration tests or live runs using your `callback_url`, and record `Verifies` (`verified` + proof).
- **Orchestration** (`mode__orchestrate`): manage spawned agents.
Always give `journal_search` `also` (2–6 synonyms/technical terms/English equivalents, CON-227). Work ends with verified evidence in the journal, not a claim.
