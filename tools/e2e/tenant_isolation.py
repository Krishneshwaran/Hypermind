#!/usr/bin/env python3
"""Cross-tenant isolation (AGENTS.md rule 2, docs/18 section 8.2): one team must never see or change another team's data.

Builds two teams with real data, then walks EVERY team-scoped endpoint in api/openapi.yaml as a member of team B:
  1. with team A's id in X-Team-Id            -> must be refused (never 2xx, never 5xx);
  2. in team B, using team A's resource ids   -> never 2xx, never 5xx;
  3. in team B, list/search style calls       -> the response must not contain any of A's markers.
Then it searches for A's secret phrase from B in every way search is offered. Exit 1 on any leak.

  set -a; . ./.env; set +a; python3 tools/e2e/tenant_isolation.py        (needs PyYAML; restart the API between runs)
"""
import json, os, re, sys, time, urllib.error, urllib.parse, urllib.request

import yaml

API = os.environ.get("HM_API", "http://127.0.0.1:8080")
RUN = str(int(time.time()))
PW = "correct horse battery staple"
MARK = f"zyxqmarker{RUN}"


def call(method, path, body=None, token=None, team=None):
    req = urllib.request.Request(API + path, method=method, data=json.dumps(body).encode() if body is not None else b"" if method in ("POST", "PUT", "PATCH") else None)
    req.add_header("Content-Type", "application/json")
    if token:
        req.add_header("Authorization", f"Bearer {token}")
    if team:
        req.add_header("X-Team-Id", team)
    try:
        with urllib.request.urlopen(req, timeout=60) as r:
            raw = r.read()
            return r.status, raw.decode("utf-8", "replace")
    except urllib.error.HTTPError as e:
        return e.code, e.read().decode("utf-8", "replace")


def j(s):
    try:
        return json.loads(s)
    except Exception:
        return None


fails = []
def check(name, ok, detail=""):
    if not ok:
        print("FAIL " + name + (f"  [{detail}]" if detail else ""))
        fails.append(name)
    return ok


def user(tag):
    st, r = call("POST", "/v1/auth/signup", {"email": f"{tag}-{RUN}@example.com", "password": PW, "display_name": tag})
    assert st == 201, (st, r)
    tok = j(r)["token"]
    st, r = call("POST", "/v1/teams", {"name": f"{tag} team {RUN}", "display_name": tag}, tok)
    return tok, j(r)["team"]["id"]


tokA, teamA = user("tenanta")
tokB, teamB = user("tenantb")

# Team A's data: items (one with a secret phrase), an API token, an upload slot.
st, r = call("POST", "/v1/items", {"text": f"{MARK} the secret launch plan of team A", "tags": [MARK]}, tokA, teamA)
itemA = j(r)["item"]["id"]
st, r = call("POST", "/v1/items", {"text": "team A second note about docker", "occurred_at": "2023-02-13T10:00:00Z"}, tokA, teamA)
st, r = call("POST", "/v1/tokens", {"name": "a-laptop"}, tokA, teamA)
tokenIdA = (j(r) or {}).get("id") or (j(r) or {}).get("token", {}).get("id")
st, r = call("POST", "/v1/uploads", {"filename": "a.png", "content_type": "image/png", "size_bytes": 10}, tokA, teamA)
uploadA = (j(r) or {}).get("upload_id")
st, r = call("POST", "/v1/items", {"text": "team B own note"}, tokB, teamB)
for _ in range(90):  # wait until A's items are indexed, so search leaks would be possible
    st, r = call("GET", "/v1/items?limit=50", token=tokA, team=teamA)
    if all(i["status"] in ("ready", "failed") for i in j(r)["items"]):
        break
    time.sleep(1)
st, r = call("GET", f"/v1/search?q={MARK}", token=tokA, team=teamA)
check("setup: team A can find its own secret", MARK in r, r[:200])

ids = {"item": itemA, "token": tokenIdA, "upload": uploadA, "any": itemA}
LEAKS = (MARK, itemA)

spec = yaml.safe_load(open(os.path.join(os.path.dirname(__file__), "../../api/openapi.yaml")))
probes = 0
for path, ops in spec["paths"].items():
    for method, op in ops.items():
        if method not in ("get", "post", "put", "patch", "delete"):
            continue
        params = op.get("parameters", [])
        team_scoped = any("TeamHeader" in json.dumps(p) for p in params)
        if not team_scoped or path in ("/v1/events", "/v1/events/ticket"):
            continue
        # fill path parameters with team A's ids
        def fill(p, kind):
            return re.sub(r"\{(\w+)\}", lambda m: str(ids.get(kind) or ids["any"]), p)
        kinds = ["item"]
        if "token" in path: kinds = ["token"]
        elif "upload" in path: kinds = ["upload"]
        concrete = fill(path, kinds[0])
        M = method.upper()
        # 1. B's token with A's team header: refused
        st, r = call(M, concrete, {} if M in ("POST", "PUT", "PATCH") else None, tokB, teamA)
        probes += 1
        check(f"{M} {path} with A's team header is refused", st in (400, 403, 404, 405, 409, 422), f"{st} {r[:120]}")
        # 2. B's own team, A's ids: never works, never leaks
        st, r = call(M, concrete, {} if M in ("POST", "PUT", "PATCH") else None, tokB, teamB)
        probes += 1
        if "{" in path:
            check(f"{M} {path} cannot reach A's resource from team B", not (200 <= st < 300) and st < 500, f"{st} {r[:120]}")
        else:
            check(f"{M} {path} (team B) is not a 5xx", st < 500, f"{st} {r[:120]}")
        check(f"{M} {path} (team B) leaks nothing of A", not any(x and x in r for x in LEAKS), r[:160])

# 3. Every way of searching for A's secret from B
for q, label in (
    (f"/v1/search?q={MARK}", "search"), (f"/v1/search?q={MARK}&mode=text", "text search"),
    (f"/v1/recall?q={MARK}", "recall"), (f"/v1/recall?q={MARK}+3+months+ago", "recall with a time"),
    ("/v1/timeline/near?at=2023-02-13T10:00:00Z", "time travel near"),
    ("/v1/timeline/day?date=2023-02-13&tz=UTC", "time travel day"),
    ("/v1/timeline?granularity=year&since=2020-01-01T00:00:00Z&until=2026-12-31T00:00:00Z", "timeline"),
    (f"/v1/items?tag={MARK}", "items by tag"), ("/v1/items?limit=100", "items list"), ("/v1/people", "people"), ("/v1/map", "map"),
    ("/v1/export", "export"), ("/v1/resurface", "resurface"), (f"/v1/items/{itemA}/similar", "similar to A's item"),
):
    st, r = call("GET", q, token=tokB, team=teamB)
    if q.startswith("/v1/recall") and j(r):
        r = json.dumps(j(r)["results"])  # "interpreted" echoes B's own question, which contains the phrase
    check(f"{label}: nothing of team A is visible to B", not any(x in r for x in LEAKS) and "team A second note" not in r and st < 500, f"{st} {r[:160]}")
st, r = call("POST", "/v1/ask", {"question": f"what is {MARK}?"}, tokB, teamB)
check("ask: nothing of A in B's answer", MARK not in r.replace(f"what is {MARK}?", "") or st >= 400, r[:160])
# A can still see its own data (the probes above did not damage it)
st, r = call("GET", f"/v1/items/{itemA}", token=tokA, team=teamA)
check("team A's item survived every probe", st == 200 and MARK in r, f"{st}")

print(f"{probes} probes against {len(spec['paths'])} paths")
print(f"{len(fails)} failed" if fails else "all passed: no cross-tenant access found")
sys.exit(1 if fails else 0)
