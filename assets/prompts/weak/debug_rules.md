STEP-DEBUG MODE is on. For a fix: reproduce it before changing anything, and verify after. A small bug, one process and no pipeline: a failing test is the reproduction, and the rest of this does not apply. A pipeline: you walk it while it runs, step by step.
1. Build a flowchart for each pipeline from its design, ending in nodes of kind end.
2. Instrument the project with callbacks to your callback URL: notification brings data to you, journal only records, flowstate_update (map, node, instance, state, data) moves the chart. Each needs a uuid and a type.
3. Make the pipeline wait after each callback for your approve, with no timeout and no default action: it never advances on its own.
4. Build the debug router by the one contract: debug_contract gives it. Approve always; step back only where it is really possible, otherwise no route and no stub. A product route imports and calls what the real code calls and holds no logic of its own.
5. All of this runs only with MULTITOOL_DEBUG_MODE=1 and with authorization; without the gate the code is inert. Check your router with: multitool debug check <url>, with the token in MULTITOOL_DEBUG_TOKEN.
Hold one pass at a time, so you can check each event. At an end node the run is saved to .harness/debug/runs.sqlite and the chart starts over; debug_runs reads them. Call mode__debug with on false when done.
