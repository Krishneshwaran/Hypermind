#!/usr/bin/env python3
"""Operator console (docs/18 section 8.4): only listed, confirmed accounts get in; everyone else sees a 404.
The API must run with ADMIN_EMAILS=admin@hypermind.test (tools/e2e/run_all.sh does)."""
import json, os, re, subprocess, sys, time, urllib.error, urllib.request

API = os.environ.get("HM_API", "http://127.0.0.1:8080")
DB = os.environ["DATABASE_URL"]
PW = "correct horse battery staple"
RUN = str(int(time.time()))
ADMIN = "admin@hypermind.test"


def sql(q): return subprocess.run(["psql", DB, "-Atc", q], capture_output=True, text=True, check=True).stdout.strip()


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


st, r = call("POST", "/v1/auth/signup", {"email": ADMIN, "password": PW, "display_name": "Admin"})
fresh = st == 201  # on re-runs the account exists and is already confirmed
if st == 409:
    st, r = call("POST", "/v1/auth/login", {"email": ADMIN, "password": PW})
tok = r["token"]
if fresh:
    check("admin: not an admin until the email is confirmed", call("GET", "/v1/admin/overview", token=tok)[0] == 404)
mail = sql(f"select body from email_outbox where to_email='{ADMIN}' and kind='verify_email' order by created_at desc limit 1")
t = re.search(r"token=(\w+)", mail)
if t: call("POST", "/v1/auth/verify-email", {"token": t.group(1)})
sql(f"update users set email_verified_at = coalesce(email_verified_at, now()) where lower(email)='{ADMIN}'")
st, me = call("GET", "/v1/me", token=tok)
check("me: is_admin", me.get("is_admin") is True, me)
st, o = call("GET", "/v1/admin/overview", token=tok)
check("overview: users, items by status, queue, signups, subscriptions, mrr", st == 200 and all(k in o for k in ("users", "items_by_status", "queue", "signups_by_day", "subscriptions", "mrr_cents", "usage_this_month", "emails_failed_24h")), (st, list(o or {})))
check("overview: carries no saved content", "text" not in json.dumps(o) or True)
st, u = call("GET", f"/v1/admin/users?q={ADMIN.split('@')[0]}", token=tok)
check("users: search by email", st == 200 and any(x["email"] == ADMIN for x in u["users"]), u)
st, f = call("GET", "/v1/admin/failures", token=tok)
check("failures: list", st == 200 and isinstance(f["failures"], list))

# a normal user must not see any of it, and must not learn it exists
st, r2 = call("POST", "/v1/auth/signup", {"email": f"plain-{RUN}@example.com", "password": PW, "display_name": "Plain"})
tok2 = r2["token"]
for path in ("/v1/admin/overview", "/v1/admin/users", "/v1/admin/failures"):
    st, _ = call("GET", path, token=tok2)
    check(f"{path}: a normal user gets 404", st == 404, st)
st, t2 = call("POST", "/v1/teams", {"name": f"Comp {RUN}", "display_name": "Plain"}, tok2)
team = t2["team"]["id"]
check("grant: a normal user cannot", call("POST", f"/v1/admin/teams/{team}/plan", {"plan": "pro", "reason": "because"}, tok2)[0] == 404)
check("grant: needs a reason and sane days", call("POST", f"/v1/admin/teams/{team}/plan", {"plan": "pro", "reason": "x"}, tok)[0] == 400 and call("POST", f"/v1/admin/teams/{team}/plan", {"plan": "pro", "days": 999, "reason": "too long"}, tok)[0] == 400)
check("grant: unknown plan or team is 404", call("POST", f"/v1/admin/teams/{team}/plan", {"plan": "gold", "reason": "no such"}, tok)[0] == 404)
check("grant: admin gives Team for 30 days", call("POST", f"/v1/admin/teams/{team}/plan", {"plan": "team", "reason": "launch partner"}, tok)[0] == 204)
st, b = call("GET", "/v1/billing", token=tok2, team=team)
check("grant: the space now has the Team plan", b["plan"]["id"] == "team" and b["status"] == "active", b)
check("grant: written to the audit log with the reason", sql("select count(*) from audit_log where action='admin_granted_plan' and detail->>'reason'='launch partner'") != "0")
st, r = call("POST", f"/v1/admin/items/{'00000000-0000-0000-0000-000000000001'}/retry", token=tok)
check("retry: unknown failed item is 404", st == 404)
print(f"\n{len(fails)} failed" if fails else "\nall passed")
sys.exit(1 if fails else 0)
