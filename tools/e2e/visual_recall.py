#!/usr/bin/env python3
"""End-to-end check of visual recall (docs/18 section 5): the "black screen with a countdown" memory.

Uploads generated screenshots (needs PIL: run with the worker's python), waits for the worker, then asks vague
questions through GET /v1/recall. Needs a running local stack with migrations 0009 + 0010 and file storage.
Uses a fresh team and deletes its items at the end (which also removes their stored files).

  cd services/worker && HM_EMAIL=... HM_PASSWORD=... uv run python ../../tools/e2e/visual_recall.py
"""
import io, json, os, sys, time, urllib.error, urllib.parse, urllib.request
from datetime import datetime, timedelta, timezone

from PIL import Image, ImageDraw, ImageFont

API = os.environ.get("HM_API", "http://127.0.0.1:8080")
TEAM = ""


def call(method, path, body=None, token=None, raw=None, ctype="application/json"):
    data = raw if raw is not None else (json.dumps(body).encode() if body is not None else None)
    req = urllib.request.Request(API + path, method=method, data=data)
    if data is not None:
        req.add_header("Content-Type", ctype)
    if token:
        req.add_header("Authorization", f"Bearer {token}")
    if TEAM:
        req.add_header("X-Team-Id", TEAM)
    try:
        with urllib.request.urlopen(req, timeout=60) as r:
            b = r.read()
            return r.status, (json.loads(b) if b else None)
    except urllib.error.HTTPError as e:
        b = e.read()
        return e.code, (json.loads(b) if b else None)


fails = []
def check(name, ok, detail=""):
    print(("PASS " if ok else "FAIL ") + name + (f"  [{detail}]" if detail and not ok else ""))
    if not ok:
        fails.append(name)


def font(size):
    try:
        return ImageFont.load_default(size=size)
    except TypeError:
        return ImageFont.load_default()


def picture(bg, text, size=80, fg=(255, 255, 255), lines=None):
    im = Image.new("RGB", (800, 450), bg)
    d = ImageDraw.Draw(im)
    if lines:
        for i, ln in enumerate(lines):
            d.text((40, 30 + i * 42), ln, fill=fg, font=font(30))
    else:
        d.text((130, 150), text, fill=fg, font=font(size))
    buf = io.BytesIO()
    im.save(buf, "PNG")
    return buf.getvalue()


st, login = call("POST", "/v1/auth/login", {"email": os.environ["HM_EMAIL"], "password": os.environ["HM_PASSWORD"]})
tok = login["token"]
st, t = call("POST", "/v1/teams", {"name": f"e2e-visual-{int(time.time())}", "display_name": "E2E"}, tok)
TEAM = t["team"]["id"]

now = datetime.now(timezone.utc)
def ago(days): return (now - timedelta(days=days)).strftime("%Y-%m-%dT%H:%M:%SZ")

mem = {}
def upload(label, png, seen):
    st, u = call("POST", "/v1/uploads", {"filename": f"{label}.png", "content_type": "image/png", "size_bytes": len(png)}, tok)
    assert st in (200, 201), (st, u)
    st, _ = call("PUT", f"/v1/uploads/{u['upload_id']}/content", token=tok, raw=png, ctype="image/png")
    assert st in (200, 204), st
    st, _ = call("POST", f"/v1/uploads/{u['upload_id']}/complete", token=tok)
    assert st in (200, 204), st
    st, it = call("POST", "/v1/items", {"upload_id": u["upload_id"], "occurred_at": seen, "occurred_precision": "day"}, tok)
    assert st == 202, (st, it)
    mem[label] = it["item"]["id"]

upload("countdown", picture((0, 0, 0), "00:10:23"), ago(92))                       # the memory: black + countdown, 3 months ago
upload("countdown_old", picture((0, 0, 0), "02:15:09"), ago(500))                  # same look, a year and a half ago
upload("black_code", picture((8, 8, 8), "", fg=(220, 220, 220),
       lines=["function add(a, b) { return a + b; }", "const total = add(1, 2);", "class Cart { run() { return 1; } }",
              "import { add } from './math';", "export default function main() { return 0; }"]), ago(95))
upload("white_pricing", picture((250, 250, 250), "Pricing plans", 60, fg=(20, 20, 20)), ago(94))
upload("red_title", picture((200, 20, 20), "HELLO", 90), ago(40))
st, n = call("POST", "/v1/items", {"text": "Product launch next week: the new phone is announced on Friday.", "occurred_at": ago(91)}, tok)
mem["note"] = n["item"]["id"]
ids = set(mem.values())
for _ in range(150):
    st, lst = call("GET", "/v1/items?limit=50", token=tok)
    if all(i["status"] in ("ready", "failed") for i in lst["items"]):
        break
    time.sleep(1)
check("all items processed", all(i["status"] == "ready" for i in lst["items"]), [(i["id"][:6], i["status"], i.get("error")) for i in lst["items"] if i["status"] != "ready"])

def recall(q):
    st, r = call("GET", "/v1/recall?" + urllib.parse.urlencode({"q": q}), token=tok)
    assert st == 200, (st, r)
    name = {v: k for k, v in mem.items()}
    return r, [name.get(x["item"]["id"], "?") for x in r["results"]]

r, order = recall("a black screen with a countdown I saw 3 months ago")
check("interpreted: dark screen + timer + time", r["interpreted"]["visual"] == ["dark_screen", "timer"] and r["interpreted"]["time"]["phrase"] == "3 months ago", r["interpreted"])
check("countdown memory is rank 1", order[:1] == ["countdown"], [(n, round(x["score"], 3), [w["kind"] for w in x["why"]], x["match"]["kind"]) for n, x in zip(order, r["results"])])
top = r["results"][0]
kinds = {w["kind"] for w in top["why"]}
check("why: visual and time are explained", {"visual", "time"} <= kinds, top["why"])
check("the same-looking older countdown is lower than the right one", order.index("countdown") < order.index("countdown_old"), order)

r, order = recall("countdown")
check("'countdown' alone finds both countdown screens at the top", set(order[:2]) == {"countdown", "countdown_old"}, order)
r, order = recall("red background")
check("'red background' finds the red slide", order[:1] == ["red_title"], order)
r, order = recall("white screen pricing")
check("'white screen pricing' finds the pricing slide", order[:1] == ["white_pricing"], order)
r, order = recall("code on the screen")
check("'code on the screen' finds the code frame", order[:1] == ["black_code"], order)
r, order = recall("3 months ago")
check("a time alone returns what was seen around then", set(order[:4]) >= {"countdown", "black_code", "white_pricing", "note"} and "countdown_old" not in order[:4], order)
st, r = call("GET", "/v1/recall?q=", token=tok)
check("empty question refused", st == 400)

if os.environ.get("HM_KEEP"):
    print("kept items in team", TEAM); sys.exit(1 if fails else 0)
# clean up: deleting an item removes its stored files too
for label, i in mem.items():
    call("DELETE", f"/v1/items/{i}", token=tok)
st, lst = call("GET", "/v1/items?limit=50", token=tok)
check("clean up", lst["items"] == [], lst)
print(f"\n{len(fails)} failed" if fails else "\nall passed")
sys.exit(1 if fails else 0)
