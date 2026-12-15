#!/usr/bin/env python3
"""Recall quality, measured (docs/18 section 5): how often does the right memory come back for a vague description?

Cases are one JSON object per line:
  {"query": "black screen with a countdown 3 months ago", "expect": {"title_contains": "countdown"}}
  {"query": "red slide last summer",                       "expect": {"item_id": "..."}}
`expect` may also have "url_contains". A case passes at rank k if the expected item is in the first k results.
Prints top-1, top-5, top-10 and mean reciprocal rank, plus every miss. Write the real cases from real memories:
nothing in the ranking should change without this number going the right way.

  HM_API=http://127.0.0.1:8080 HM_EMAIL=... HM_PASSWORD=... HM_TEAM=<uuid> python3 tools/eval/recall_eval.py cases.jsonl
Exit code 1 if top-5 is below --min-top5 (default 0, i.e. report only; set it in CI once there is a baseline).
"""
import argparse, json, os, sys, urllib.error, urllib.parse, urllib.request

API = os.environ.get("HM_API", "http://127.0.0.1:8080")


def call(path, token=None, team=None, body=None):
    req = urllib.request.Request(API + path, data=json.dumps(body).encode() if body else None,
                                 method="POST" if body else "GET", headers={"Content-Type": "application/json"})
    if token:
        req.add_header("Authorization", f"Bearer {token}")
    if team:
        req.add_header("X-Team-Id", team)
    with urllib.request.urlopen(req, timeout=60) as r:
        return json.loads(r.read())


def matches(item, expect):
    if "item_id" in expect:
        return item["id"] == expect["item_id"]
    if "title_contains" in expect:
        return expect["title_contains"].lower() in (item.get("title") or "").lower()
    if "url_contains" in expect:
        return expect["url_contains"].lower() in (item.get("url") or "").lower()
    raise SystemExit(f"case has no usable 'expect': {expect}")


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("cases")
    ap.add_argument("--min-top5", type=float, default=0.0)
    ap.add_argument("--limit", type=int, default=10)
    a = ap.parse_args()
    tok = call("/v1/auth/login", body={"email": os.environ["HM_EMAIL"], "password": os.environ["HM_PASSWORD"]})["token"]
    team = os.environ["HM_TEAM"]
    cases = [json.loads(l) for l in open(a.cases) if l.strip() and not l.startswith("#")]
    ranks, misses = [], []
    for c in cases:
        res = call("/v1/recall?" + urllib.parse.urlencode({"q": c["query"], "limit": a.limit}), tok, team)["results"]
        rank = next((i + 1 for i, r in enumerate(res) if matches(r["item"], c["expect"])), None)
        ranks.append(rank)
        if rank is None or rank > 5:
            misses.append((c["query"], rank))
    n = len(ranks)
    def top(k): return sum(1 for r in ranks if r and r <= k) / n
    mrr = sum(1 / r for r in ranks if r) / n
    print(f"cases {n}  top-1 {top(1):.0%}  top-5 {top(5):.0%}  top-10 {top(10):.0%}  MRR {mrr:.3f}")
    for q, r in misses:
        print(f"  miss: rank {r or '>' + str(a.limit)}: {q}")
    sys.exit(1 if top(5) < a.min_top5 else 0)


if __name__ == "__main__":
    main()
