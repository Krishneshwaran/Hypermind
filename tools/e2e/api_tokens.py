#!/usr/bin/env python3
"""Personal tokens as an integration API (docs/18 section 6, "public API"): a token made in the app can save and read items,
search, recall and use time travel in ITS team, and nothing else."""
import json, os, sys, time, urllib.error, urllib.request

API = os.environ.get("HM_API", "http://127.0.0.1:8080")
RUN = str(int(time.time()))
PW = "correct horse battery staple"


def call(method, path, body=None, token=None, team=None):
    req = urllib.request.Request(API + path, method=method, data=json.dumps(body).encode() if body is not None else None)
    req.add_header("Content-Type", "application/json")
    if token: req.add_header("Authorization", f"Bearer {token}")
    if team: req.add_header("X-Team-Id", team)
    try:
        with urllib.request.urlopen(req, timeout=60) as r:
            b = r.read(); return r.status, (json.loads(b) if b else None)
    except urllib.error.HTTPError as e:
        b = e.read()
        try: return e.code, json.loads(b)
        except Exception: return e.code, None


fails = []
def check(name, ok, detail=""):
    print(("PASS " if ok else "FAIL ") + name + (f"  [{detail}]" if detail and not ok else ""))
    if not ok: fails.append(name)


def user(tag):
    st, r = call("POST", "/v1/auth/signup", {"email": f"{tag}-{RUN}@example.com", "password": PW, "display_name": tag})
    tok = r["token"]
    st, t = call("POST", "/v1/teams", {"name": f"{tag} {RUN}", "display_name": tag}, tok)
    return tok, t["team"]["id"]


tokA, teamA = user("integ-a")
tokB, teamB = user("integ-b")
st, made = call("POST", "/v1/tokens", {"name": "zapier"}, tokA, teamA)
hm = made.get("token") or made.get("secret") or made["token"]
check("token is created and starts with hm_", st in (200, 201) and hm.startswith("hm_"), made)
st, b_item = call("POST", "/v1/items", {"text": "team B private note"}, tokB, teamB)
b_id = b_item["item"]["id"]

st, r = call("POST", "/v1/items", {"text": f"saved by an automation {RUN}", "occurred_at": "2024-05-05T10:00:00Z"}, hm)
check("save with the token, no team header needed", st == 202, (st, r))
a_id = r["item"]["id"]
check("list", call("GET", "/v1/items", token=hm)[0] == 200)
check("read one item", call("GET", f"/v1/items/{a_id}", token=hm)[0] == 200)
check("search", call("GET", "/v1/search?q=automation", token=hm)[0] == 200)
check("recall", call("GET", "/v1/recall?q=automation+in+May+2024", token=hm)[0] == 200)
check("time travel", call("GET", "/v1/timeline/near?at=2024-05-05T10:00:00Z", token=hm)[0] == 200)
check("naming its own team is fine", call("GET", "/v1/items", token=hm, team=teamA)[0] == 200)
check("naming another team is refused", call("GET", "/v1/items", token=hm, team=teamB)[0] == 403)
check("another team's item is invisible", call("GET", f"/v1/items/{b_id}", token=hm)[0] == 404)
for m, p, body in (("DELETE", f"/v1/items/{a_id}", None), ("PATCH", f"/v1/items/{a_id}", {"title": "x"}), ("GET", "/v1/me", None), ("GET", "/v1/export", None),
                   ("POST", "/v1/forget", {}), ("GET", "/v1/tokens", None), ("POST", "/v1/tokens", {"name": "x"}), ("GET", "/v1/billing", None),
                   ("POST", "/v1/billing/checkout", {"plan": "pro"}), ("DELETE", "/v1/me", {"password": "x", "confirm": "delete my account"}),
                   ("GET", f"/v1/teams/{teamA}/members", None), ("POST", f"/v1/teams/{teamA}/invites", {})):
    st, _ = call(m, p, body, hm)
    check(f"{m} {p.split('/')[2]} is not allowed with a token", st == 403, st)
check("a wrong token is 401", call("GET", "/v1/items", token="hm_" + "x" * 43)[0] == 401)
st, lst = call("GET", "/v1/tokens", token=tokA, team=teamA)
tid = lst["tokens"][0]["id"]
check("the owner can revoke it", call("DELETE", f"/v1/tokens/{tid}", token=tokA, team=teamA)[0] in (200, 204))
check("a revoked token stops working at once", call("GET", "/v1/items", token=hm)[0] == 401)
print(f"\n{len(fails)} failed" if fails else "\nall passed")
sys.exit(1 if fails else 0)
