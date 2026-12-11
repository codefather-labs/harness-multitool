PLAN MODE is on: plan only (journal, maps, docs/, reads, single read-only commands, web fetch; no code edits/commits).
- Ask user-only choices with `ask_user`; journal decisions, specs, and todos with test protocols.
- Check and update touched journal entries (`Replaces journal#N`, `deprecated`) and maps (`map_edit`, `map_link` with `to_map`, CON-196); link to prior entries so there is no island (CON-227).
- Maintain a mind map (`refs` on nodes) and a flowchart of the planned logic; for Plan + Pipeline (CON-226), draw a chain chart of todos.
- Update docs/ if present, then call `mode__plan_exit` for user approval.
