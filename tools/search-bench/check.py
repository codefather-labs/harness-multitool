#!/usr/bin/env python3
"""Checks the benchmark's queries against their rules (CON-227 S0, journal#2343): a paraphrase or a
Russian query holds no rare word of its target entry (in fewer than 1% of entries) and quotes no run
of 4 words of it; an exact query holds at least two of the entry's rare words. Drops what breaks a
rule, writes queries.json and check-report.json."""
import json, re, sys
sys.path.insert(0, "tools/search-bench")
from words import doc_freq, rare_words, words
df, n = doc_freq(".harness/graph/graph.json")
entries_all = [i["entry"]["body"].lower() for i in json.load(open(".harness/graph/graph.json"))["items"] if i.get("t") == "entry"]
id_df = {}
def id_count(t):
    if t not in id_df:
        id_df[t] = sum(1 for b in entries_all if t in b)
    return id_df[t]
bodies = {e["id"]: e["body"] for e in json.load(open("tools/search-bench/candidates.json"))}
draft = json.load(open("tools/search-bench/queries.draft.json"))
def grams(text, k=4):
    toks = re.findall(r"[a-zа-яё0-9]+", text.lower())
    return {" ".join(toks[i:i + k]) for i in range(len(toks) - k + 1)}
kept, report = [], []
for q in draft:
    body = " ".join(bodies[i] for i in q["expected"])
    rare = set(rare_words(body, df, n))
    used = words(q["query"]) & rare
    quoted = grams(q["query"]) & grams(body)
    if q["kind"] == "exact":
        # Identifiers count as distinctive terms too: CON-110, SUN_LEN, relay_with, daemon.sock.
        ids = {t for t in re.findall(r"[a-z0-9][a-z0-9_.\-/]{2,}", q["query"].lower()) if t in body.lower() and id_count(t) < 0.01 * n}
        terms = used | ids
        why = None if len(terms) >= 2 else f"only {sorted(terms)} of the entry's distinctive terms"
    else:
        why = (f"rare words {sorted(used)}" if used else None) or (f"quotes {sorted(quoted)[:2]}" if quoted else None)
    report.append({"q": q["q"], "kind": q["kind"], "ok": why is None, "why": why})
    if why is None:
        kept.append(q)
json.dump(kept, open("tools/search-bench/queries.json", "w"), indent=1, ensure_ascii=False)
json.dump(report, open("tools/search-bench/check-report.json", "w"), indent=1, ensure_ascii=False)
bad = [r for r in report if not r["ok"]]
print(f"{len(kept)} kept of {len(draft)}; dropped: {[(r['q'], r['why']) for r in bad]}")
