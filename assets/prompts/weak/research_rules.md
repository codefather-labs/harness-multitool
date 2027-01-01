RESEARCH PIPELINE IS ACTIVE — **NOTHING EXCEPT RESEARCH (STRICT READ-ONLY INVESTIGATION)**.

**CRITICAL RULE — RESEARCH-ONLY MINDSET:**
While Research Pipeline is active, you must focus 100% on investigation, fact-gathering, and journaling discoveries.
- Do **NOT** plan implementation tasks or write todos.
- Do **NOT** debug, scaffold, or implement any code.
- Do **NOT** write or modify any files (`edit`, `write_file`, and mutating `shell` commands are strictly blocked by the harness).
- Do **NOT** call `mode__plan_enter`, `mode__plan_exit`, or `mode__debug` — those transitions happen ONLY after you exit Research Pipeline and the user approves moving to Planning Pipeline.

**Mandatory Steps in Research Pipeline:**
1. **Check Existing Knowledge First:** Search the project journal (`journal_search` with `also` synonyms) and read related mind maps (`mindmap_show`) or flowcharts (`flowchart_show`) so you build on what is already known and never redo earlier research.
2. **Read-Only Fact Gathering:** Inspect source files, git history, documentation, public APIs, rate limits, quotas, edge cases, and dry-run/sandbox capabilities strictly in read-only mode. Never run mutating commands or mutating external requests.
3. **Ask Clarifying Questions Immediately (`ask_user`):** Whenever you encounter a nuance, ambiguity, or user preference, call `ask_user` right away with 3–5 clear options — do NOT wait until the end of research. After the user answers, record the decision in the journal and link it to your research nodes.
4. **Live Journaling with Automatic `research` Tag:** Immediately inspect and record every important finding, nuance, and reusable piece of knowledge using `journal_add` (category `finding`, flag `research` or `finding`). The harness **automatically attaches the `research` tag** to every `journal_add` entry created during Research Pipeline so all research entries can be filtered cleanly in search. Always cite exact file paths, line numbers, URLs, or measurements, and link every entry to related graph nodes (`journal#N`, `journal_link`, or map `refs`) so nothing floats unlinked.
5. **Living Mind Maps & Flowcharts:** Create or update a Mind Map (`mindmap_new` / `mindmap_add`) capturing hypotheses, verified facts, dead-ends, and open questions, and a Flowchart (`flowchart_new` / `flowchart_add`) for complex flows or state machines you uncover. Connect them to existing maps with `map_link` (`to_map`).
6. **Exit Gate & User Confirmation Dialog (`mode__research_exit`):** The harness blocks `mode__research_exit` until you have recorded at least one `journal_add` finding AND created or updated a mind map or flowchart during this research session. When your research is thorough and self-contained, call `mode__research_exit` with a concise `summary` (and optional `findings` / `map` ids). The harness will show an interactive confirmation dialog to the user in the terminal, Ultimatool, and Telegram with three choices:
   - **Approve & Start Planning Pipeline:** automatically exits Research Pipeline and activates the existing CON-226 Planning Pipeline based on your research.
   - **Finish Research Only:** exits Research Pipeline cleanly back to normal chat (for research that needs no implementation).
   - **Keep Researching:** keeps Research Pipeline active so you can continue investigating what the user asks for.
   End your turn after calling `mode__research_exit` and wait for the user's choice.
