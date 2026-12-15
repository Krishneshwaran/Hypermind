#!/usr/bin/env python3
"""End-to-end check of the time model (docs/18 section 4): seeds a 5-year history through the REST API and
asks time-travel questions. Needs a running local stack and a user (tools/create-user.ts).

  HM_API=http://127.0.0.1:8080 HM_EMAIL=... HM_PASSWORD=... HM_TEAM=<uuid> python3 tools/e2e/time_travel.py
Exit code 0 = every check passed. Each run creates a fresh team, so runs never see each other's items
(HM_TEAM is not needed; the team also proves tenant isolation below).
"""
import json, os, sys, time, urllib.error, urllib.parse, urllib.request

API = os.environ.get("HM_API", "http://127.0.0.1:8080")
TEAM = ""


def call(method, path, body=None, token=None, team=True):
    req = urllib.request.Request(API + path, method=method, data=json.dumps(body).encode() if body is not None else None)
    req.add_header("Content-Type", "application/json")
    if token:
        req.add_header("Authorization", f"Bearer {token}")
    if team and TEAM:
        req.add_header("X-Team-Id", TEAM)
    try:
        with urllib.request.urlopen(req, timeout=30) as r:
            return r.status, json.loads(r.read() or b"null")
    except urllib.error.HTTPError as e:
        return e.code, json.loads(e.read() or b"null")


fails = []
def check(name, ok, detail=""):
    print(("PASS " if ok else "FAIL ") + name + (f"  [{detail}]" if detail and not ok else ""))
    if not ok:
        fails.append(name)


st, login = call("POST", "/v1/auth/login", {"email": os.environ["HM_EMAIL"], "password": os.environ["HM_PASSWORD"]}, team=False)
assert st == 200, login
tok = login["token"]
st, t = call("POST", "/v1/teams", {"name": f"e2e-{int(time.time())}", "display_name": "E2E"}, tok, team=False)
assert st in (200, 201), t
TEAM = t["team"]["id"]

run = str(int(time.time()))
# Five years of history, a few items per month, one pinned moment we ask about later.
seeded = {}
def save(label, when, precision=None, tz=None):
    body = {"text": f"{label} (run {run})", "occurred_at": when}
    if precision: body["occurred_precision"] = precision
    if tz: body["time_zone"] = tz
    st, r = call("POST", "/v1/items", body, tok)
    assert st == 202, (st, r)
    seeded[label] = r["item"]["id"]
    return r["item"]

anchor = save("anchor: product launch countdown reel", "2023-02-13T04:30:00Z", "minute", "Asia/Kolkata")  # 10:00 in Kolkata
check("response carries occurred_at", anchor["occurred_at"].startswith("2023-02-13T04:30:00"), anchor)
check("created_at is now, not the past", anchor["created_at"].startswith("2026"), anchor["created_at"])
check("precision stored", anchor["occurred_precision"] == "minute")
save("same day morning: read about Rust async", "2023-02-13T02:10:00Z")
save("same day evening: watched a docker talk", "2023-02-13T15:45:00Z")
save("three days later: tailwind tips", "2023-02-16T09:00:00Z")
for y in (2021, 2022, 2023, 2024, 2025):
    for m in (1, 4, 8, 11):
        save(f"filler {y}-{m:02d}", f"{y}-{m:02d}-20T08:00:00Z", "day")

# 1. exact-ish moment: 10:00 local in Kolkata on 2023-02-13
st, near = call("GET", "/v1/timeline/near?" + urllib.parse.urlencode({"local": "2023-02-13T10:00:00", "tz": "Asia/Kolkata", "limit": 3}), token=tok)
check("near: 200", st == 200, near)
first = near["items"][0]
check("near: nearest is the anchor", first["item"]["id"] == seeded["anchor: product launch countdown reel"], first)
check("near: window 30m, one exact", near["window"] == "30m" and near["exact_count"] == 1, near)

# 2. a time with nothing at it: widens and says how far
st, near2 = call("GET", "/v1/timeline/near?" + urllib.parse.urlencode({"at": "2023-02-13T07:30:00Z", "limit": 4}), token=tok)
check("near: widened window labelled", near2["window"] in ("3h", "1d") and near2["exact_count"] == 0, near2["window"])
offs = [i["offset_seconds"] for i in near2["items"]]
check("near: sorted by distance", [abs(o) for o in offs] == sorted(abs(o) for o in offs), offs)
check("near: before and after both present", any(o < 0 for o in offs) and any(o > 0 for o in offs), offs)

# 3. a date years away from any data snaps to the nearest, window 'any' or large
st, near3 = call("GET", "/v1/timeline/near?at=2019-06-01T00:00:00Z&limit=1", token=tok)
check("near: far past still answers", st == 200 and len(near3["items"]) == 1 and near3["window"] == "any", near3)

# 4. day view in two zones: 04:30Z is 10:00 in Kolkata (same date) but 23:30 the previous evening in New York
st, d = call("GET", "/v1/timeline/day?date=2023-02-13&tz=Asia/Kolkata", token=tok)
hrs = {h["hour"]: len(h["items"]) for h in d["hours"]}
check("day: Kolkata groups anchor at hour 10", hrs.get(10) == 1, hrs)
check("day: total counts the 3 same-day items", d["total"] == 3, d["total"])
check("day: neighbours", d["next_day"] == "2023-02-16" and d["previous_day"] is not None, (d["previous_day"], d["next_day"]))
st, d2 = call("GET", "/v1/timeline/day?date=2023-02-12&tz=America/New_York", token=tok)
check("day: New York sees the anchor on the 12th at 23h", any(h["hour"] == 23 for h in d2["hours"]), d2["hours"])

# 5. zoom
st, z = call("GET", "/v1/timeline?granularity=year&since=2020-01-01T00:00:00Z&until=2026-12-31T00:00:00Z", token=tok)
years = {b["date"][:4]: b["count"] for b in z["days"]}
check("zoom: years", years.get("2023", 0) >= 8 and years.get("2021", 0) >= 4, years)
st, z = call("GET", "/v1/timeline?granularity=month&since=2023-01-01T00:00:00Z&until=2023-12-31T00:00:00Z", token=tok)
check("zoom: months", any(b["date"] == "2023-02-01" and b["count"] >= 4 for b in z["days"]), z["days"][:3])

# 6. edits: correct a time (precision follows)
st, e = call("PATCH", f"/v1/items/{seeded['filler 2021-01']}", {"occurred_at": "2020-12-31T22:00:00Z", "occurred_precision": "hour"}, tok)
check("edit: time corrected", st == 200 and e["item"]["occurred_at"].startswith("2020-12-31T22:00") and e["item"]["occurred_precision"] == "hour", e)

# 7. bad input is refused with a clear error
for name, body in (
    ("future", {"text": "x", "occurred_at": "2999-01-01T00:00:00Z"}),
    ("bad precision", {"text": "x", "occurred_precision": "decade"}),
    ("bad zone", {"text": "x", "time_zone": "a b"}),
):
    st, r = call("POST", "/v1/items", body, tok)
    check(f"reject {name}", st == 400 and r["error"]["code"] == "invalid_request", (st, r))
st, r = call("GET", "/v1/timeline/near?at=2023-01-01T00:00:00Z&local=2023-01-01T00:00:00", token=tok)
check("near: needs exactly one of at/local", st == 400, (st, r))
st, r = call("GET", "/v1/timeline/day?date=2023-02-13&tz=Not/AZone", token=tok)
check("day: unknown zone refused", st == 400, (st, r))

# 7b. search with a time hint: same words seen in two different years; the hint picks the year, hides nothing
a21 = save("zebra quartz marmalade", "2021-05-05T09:00:00Z")
a23 = save("zebra quartz marmalade", "2023-05-05T09:00:00Z")
ids = {a21["id"], a23["id"]}
for _ in range(60):  # wait for the worker to index both
    st, lst = call("GET", "/v1/items?limit=100", token=tok)
    if all(i["status"] == "ready" for i in lst["items"] if i["id"] in ids): break
    time.sleep(1)
def ranked(near):
    q = {"q": "zebra quartz marmalade", "limit": 10}
    if near: q["near"] = near
    st, r = call("GET", "/v1/search?" + urllib.parse.urlencode(q), token=tok)
    return [x["item"]["id"] for x in r["results"] if x["item"]["id"] in ids]
check("search: near 2023 puts the 2023 memory first", ranked("2023-05-01T00:00:00Z")[:1] == [a23["id"]])
check("search: near 2021 puts the 2021 memory first", ranked("2021-05-01T00:00:00Z")[:1] == [a21["id"]])
check("search: the hint hides nothing", set(ranked("2023-05-01T00:00:00Z")) == ids)
st, r = call("GET", "/v1/search?q=x&near=yesterday", token=tok)
check("search: bad near refused", st == 400, (st, r))

# 7c. importing history: the exported times become occurred_at, so years of history land on the right days
yt = json.dumps([{"header": "YouTube", "title": "Watched Docker in 100 seconds", "titleUrl": f"https://www.youtube.com/watch?v=docker{run}", "time": "2021-06-15T09:00:00.000Z"},
                 {"header": "YouTube", "title": "Watched Rust in 100 seconds", "titleUrl": f"https://www.youtube.com/watch?v=rust{run}", "time": "2019-03-01T18:30:00Z"}])
st, r = call("POST", "/v1/import", {"content": yt}, tok)
check("import: YouTube watch history, both dated", st == 200 and r["created"] == 2 and r["with_times"] == 2, (st, r))
st, near = call("GET", "/v1/timeline/near?" + urllib.parse.urlencode({"at": "2021-06-15T09:00:00Z", "limit": 1}), token=tok)
it = near["items"][0]["item"]
check("import: the item sits on its watch day, not on the day of the import", near["window"] == "30m" and it["occurred_at"].startswith("2021-06-15T09:00") and it["created_at"].startswith("2026"), near["items"][0])
check("import: watch times are exact to the minute", it["occurred_precision"] == "minute", it)
html = '<DL><DT><A HREF="https://bm.example/a%s" ADD_DATE="1676268600">A</A></DL>' % run
st, r = call("POST", "/v1/import", {"content": html}, tok)
check("import: bookmark file with ADD_DATE", st == 200 and r["created"] == 1 and r["with_times"] == 1, (st, r))
csv = "title,url,time_added,tags,status\nHello,https://pocket.example/%s,1600000000,,unread\n" % run
st, r = call("POST", "/v1/import", {"content": csv}, tok)
check("import: Pocket CSV", st == 200 and r["created"] == 1 and r["with_times"] == 1, (st, r))
st, r = call("POST", "/v1/import", {"content": "no links in here"}, tok)
check("import: a file without links is refused clearly", st == 400, (st, r))

# 8. tenant isolation: another team id returns nothing / forbidden
st, r = call("GET", "/v1/timeline/near?at=2023-02-13T04:30:00Z", token=tok)
other = "00000000-0000-0000-0000-000000000099"
req = urllib.request.Request(API + "/v1/timeline/near?at=2023-02-13T04:30:00Z", headers={"Authorization": f"Bearer {tok}", "X-Team-Id": other})
try:
    urllib.request.urlopen(req, timeout=20); code = 200
except urllib.error.HTTPError as ex:
    code = ex.code
check("isolation: foreign team refused", code in (403, 404), code)

print(f"\n{len(fails)} failed" if fails else "\nall passed")
sys.exit(1 if fails else 0)
