"""Words as the benchmark counts them (CON-227 S0): lowercase runs of letters or digits, of 4 or more
characters, Latin or Cyrillic. Rare: in fewer than 1% of the graph's entries."""
import json, re
WORD = re.compile(r"[a-zа-яё0-9]{4,}")
def words(text):
    return set(WORD.findall(text.lower()))
def doc_freq(graph):
    entries = [i["entry"] for i in json.load(open(graph))["items"] if i.get("t") == "entry"]
    df = {}
    for e in entries:
        for w in words(e["body"]):
            df[w] = df.get(w, 0) + 1
    return df, len(entries)
def rare_words(body, df, n):
    return sorted(w for w in words(body) if df.get(w, 0) < 0.01 * n)
