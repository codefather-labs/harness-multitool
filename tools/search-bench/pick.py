#!/usr/bin/env python3
"""Picks the benchmark's target entries from the graph export (CON-227 S0, journal#2343):
deterministic, spread over time and over categories, current (not deprecated), of a length a person
would look for. Writes candidates.json: [{id, category, kind, body}], the kind assigned in turn."""
import json, random, sys
graph = sys.argv[1] if len(sys.argv) > 1 else ".harness/graph/graph.json"
items = json.load(open(graph))["items"]
entries = [i["entry"] for i in items if i.get("t") == "entry"]
def deprecated(e):
    return any(f["flag"] == "deprecated" for f in e.get("flags", []))
pool = [e for e in entries if not deprecated(e) and e["category"] in ("decision", "finding", "bug", "specification", "lesson", "research") and 250 <= len(e["body"]) <= 1800]
pool.sort(key=lambda e: e["id"])
random.seed(20261208)
# Spread over time: one from each slice of the id range.
slices = 66
picked = []
for k in range(slices):
    part = pool[k * len(pool) // slices:(k + 1) * len(pool) // slices]
    if part:
        picked.append(random.choice(part))
kinds = ["paraphrase", "russian", "exact"]
out = [{"id": e["id"], "category": e["category"], "kind": kinds[n % 3], "body": e["body"]} for n, e in enumerate(picked)]
json.dump(out, open("tools/search-bench/candidates.json", "w"), indent=1, ensure_ascii=False)
print(len(pool), "in the pool;", len(out), "picked:", {k: sum(1 for o in out if o["kind"] == k) for k in kinds})
