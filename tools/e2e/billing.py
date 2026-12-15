#!/usr/bin/env python3
"""End-to-end check of plans, quotas and subscriptions (docs/18 section 8.3) without a real Stripe account.

Starts a tiny stand-in for the Stripe API, signs webhook events itself, and walks a space through: free plan, quota
refusals (items, files, members), checkout, subscription events, payment failure with grace period, cancellation.
The API must run with:
  STRIPE_SECRET_KEY=sk_test_local STRIPE_WEBHOOK_SECRET=whsec_local STRIPE_API_BASE=http://127.0.0.1:5056
  STRIPE_PRICE_PRO=price_pro_local STRIPE_PRICE_TEAM=price_team_local
and DATABASE_URL must be set (the script changes the free plan's limits for a moment and restores them).
"""
import hashlib, hmac, json, os, subprocess, sys, threading, time, urllib.error, urllib.parse, urllib.request
from http.server import BaseHTTPRequestHandler, HTTPServer

API = os.environ.get("HM_API", "http://127.0.0.1:8080")
DB = os.environ["DATABASE_URL"]
SECRET = os.environ.get("STRIPE_WEBHOOK_SECRET", "whsec_local")
RUN = str(int(time.time()))
PW = "correct horse battery staple"
seen = []  # requests the fake Stripe received


class FakeStripe(BaseHTTPRequestHandler):
    def do_POST(self):
        body = self.rfile.read(int(self.headers.get("Content-Length", 0))).decode()
        seen.append((self.path, dict(urllib.parse.parse_qsl(body)), self.headers.get("Authorization")))
        out = {"url": f"https://stripe.local{self.path}/{len(seen)}"}
        data = json.dumps(out).encode()
        self.send_response(200); self.send_header("Content-Type", "application/json"); self.send_header("Content-Length", str(len(data))); self.end_headers(); self.wfile.write(data)

    def log_message(self, *a):
        pass


srv = HTTPServer(("127.0.0.1", 5056), FakeStripe)
threading.Thread(target=srv.serve_forever, daemon=True).start()


def sql(q):
    return subprocess.run(["psql", DB, "-Atc", q], capture_output=True, text=True, check=True).stdout.strip()


def call(method, path, body=None, token=None, team=None, raw=None, headers=None):
    data = raw if raw is not None else (json.dumps(body).encode() if body is not None else None)
    req = urllib.request.Request(API + path, method=method, data=data)
    req.add_header("Content-Type", "application/json")
    if token: req.add_header("Authorization", f"Bearer {token}")
    if team: req.add_header("X-Team-Id", team)
    for k, v in (headers or {}).items(): req.add_header(k, v)
    try:
        with urllib.request.urlopen(req, timeout=60) as r:
            b = r.read(); return r.status, (json.loads(b) if b else None)
    except urllib.error.HTTPError as e:
        b = e.read()
        try: return e.code, json.loads(b)
        except Exception: return e.code, None


def webhook(event, secret=SECRET, ts=None, sign=True):
    raw = json.dumps(event).encode()
    ts = ts or int(time.time())
    sig = hmac.new(secret.encode(), f"{ts}.".encode() + raw, hashlib.sha256).hexdigest()
    return call("POST", "/v1/billing/webhook", raw=raw, headers={"Stripe-Signature": f"t={ts},v1={sig}" if sign else "t=1,v1=bad"})


fails = []
def check(name, ok, detail=""):
    print(("PASS " if ok else "FAIL ") + name + (f"  [{detail}]" if detail and not ok else ""))
    if not ok: fails.append(name)


def user(tag):
    st, r = call("POST", "/v1/auth/signup", {"email": f"{tag}-{RUN}@example.com", "password": PW, "display_name": tag})
    tok = r["token"]
    st, t = call("POST", "/v1/teams", {"name": f"{tag} crew {RUN}", "display_name": tag}, tok)
    return tok, t["team"]["id"], r["user"]["email"]


orig = sql("select limits::text from plans where id='free'")
try:
    tok, team, email = user("billing")
    st, b = call("GET", "/v1/billing", token=tok, team=team)
    check("free plan by default", st == 200 and b["plan"]["id"] == "free" and b["status"] == "active" and b["can_manage"] is True, (st, b))
    check("usage starts at zero with limits", b["usage"]["items_per_month"] == {"used": 0.0, "limit": 50} and b["usage"]["members"]["used"] == 1, b["usage"])
    st, pl = call("GET", "/v1/billing/plans", token=tok)
    ids = [p["id"] for p in pl["plans"]]
    check("four plans listed; pro and team purchasable, business not", ids == ["free", "pro", "team", "business"] and [p["purchasable"] for p in pl["plans"]] == [False, True, True, False], pl)

    # quotas
    sql("update plans set limits = jsonb_set(jsonb_set(limits,'{items_per_month}','3'),'{storage_mb}','1') where id='free'")
    codes = [call("POST", "/v1/items", {"text": f"note {i} {RUN}"}, tok, team)[0] for i in range(5)]
    check("items: first 3 accepted, then 402", codes == [202, 202, 202, 402, 402], codes)
    st, r = call("POST", "/v1/items", {"text": "one more"}, tok, team)
    d = r["error"]["details"]
    check("items: 402 explains limit, use, plan and reset", r["error"]["code"] == "quota_exceeded" and d["limit"] == 3 and d["used"] == 3.0 and d["plan"] == "free" and "resets_at" in d, r)
    st, b = call("GET", "/v1/billing", token=tok, team=team)
    check("usage counts the 3 saves", b["usage"]["items_per_month"]["used"] == 3.0, b["usage"])
    st, r = call("POST", "/v1/uploads", {"filename": "big.png", "content_type": "image/png", "size_bytes": 5 * 1024 * 1024}, tok, team)
    check("files: an upload over the storage cap is 402", st == 402 and r["error"]["details"]["limit_key"] == "storage_mb", (st, r))

    # members cap (free: 3 seats; open invitations count)
    codes = [call("POST", f"/v1/teams/{team}/invites", {}, tok)[0] for _ in range(3)]
    check("members: 1 owner + 2 open invites fill 3 seats, the 3rd invite is 402", codes == [201, 201, 402], codes)

    # checkout
    st, r = call("POST", "/v1/billing/checkout", {"plan": "pro"}, tok, team)
    check("checkout: returns the provider's page", st == 200 and r["url"].startswith("https://stripe.local/v1/checkout/sessions"), (st, r))
    path, form, auth = seen[-1]
    check("checkout: sent price, team and email to the provider", form.get("line_items[0][price]") == "price_pro_local" and form.get("client_reference_id") == team and form.get("customer_email") == email and form.get("mode") == "subscription" and auth == "Bearer sk_test_local", form)
    check("checkout: unbuyable plans refused", call("POST", "/v1/billing/checkout", {"plan": "free"}, tok, team)[0] == 400 and call("POST", "/v1/billing/checkout", {"plan": "business"}, tok, team)[0] == 400)
    check("portal: nothing to manage yet", call("POST", "/v1/billing/portal", token=tok, team=team)[0] == 400)
    tok2, team2, _ = user("outsider")
    check("checkout: another team's owner cannot start it for this one", call("POST", "/v1/billing/checkout", {"plan": "pro"}, tok2, team)[0] == 403)

    # webhooks
    ev = lambda i, t, o: {"id": i, "type": t, "data": {"object": o}}
    check("webhook: bad signature refused", webhook(ev("evt_bad", "x", {}), sign=False)[0] == 400)
    check("webhook: old timestamp refused (replay)", webhook(ev("evt_old", "x", {}), ts=int(time.time()) - 3600)[0] == 400)
    check("webhook: wrong secret refused", webhook(ev("evt_ws", "x", {}), secret="whsec_wrong")[0] == 400)
    now = int(time.time())
    check("webhook: checkout.session.completed", webhook(ev(f"evt_c{RUN}", "checkout.session.completed", {"customer": f"cus_{RUN}", "subscription": f"sub_{RUN}", "client_reference_id": team}))[0] == 200)
    check("portal: works once a customer exists", call("POST", "/v1/billing/portal", token=tok, team=team)[0] == 200 and seen[-1][1].get("customer") == f"cus_{RUN}")
    sub = {"id": f"sub_{RUN}", "customer": f"cus_{RUN}", "status": "active", "cancel_at_period_end": False, "current_period_start": now, "current_period_end": now + 30 * 86400,
           "metadata": {"team_id": team}, "items": {"data": [{"price": {"id": "price_pro_local"}}]}}
    check("webhook: subscription created", webhook(ev(f"evt_s{RUN}", "customer.subscription.created", sub))[0] == 200)
    st, b = call("GET", "/v1/billing", token=tok, team=team)
    check("plan is now Pro with its limits", b["plan"]["id"] == "pro" and b["status"] == "active" and b["usage"]["items_per_month"]["limit"] == 2000 and b["has_customer"], b)
    check("pro: saving works again", call("POST", "/v1/items", {"text": "after upgrade"}, tok, team)[0] == 202)
    n = sql("select count(*) from billing_events")
    check("webhook: the same event twice is handled once", webhook(ev(f"evt_s{RUN}", "customer.subscription.created", sub))[0] == 200 and sql("select count(*) from billing_events") == n)
    # payment fails: still Pro in the grace period, owner emailed
    check("webhook: payment failed", webhook(ev(f"evt_f{RUN}", "invoice.payment_failed", {"customer": f"cus_{RUN}", "subscription": f"sub_{RUN}"}))[0] == 200)
    st, b = call("GET", "/v1/billing", token=tok, team=team)
    check("past due: status shown, Pro kept during the 7-day grace", b["status"] == "past_due" and b["plan"]["id"] == "pro", b)
    check("owner was emailed about the failed payment", sql(f"select count(*) from email_outbox where to_email='{email}' and kind='payment_failed'") == "1")
    sql(f"update subscriptions set past_due_since = now() - interval '8 days' where team_id='{team}'")
    st, b = call("GET", "/v1/billing", token=tok, team=team)
    check("past due beyond the grace: back to Free limits", b["plan"]["id"] == "free", b["plan"])
    check("invoice.paid restores the plan", webhook(ev(f"evt_p{RUN}", "invoice.paid", {"subscription": f"sub_{RUN}"}))[0] == 200 and call("GET", "/v1/billing", token=tok, team=team)[1]["plan"]["id"] == "pro")
    # cancel at period end, then deletion
    sub2 = dict(sub, cancel_at_period_end=True)
    webhook(ev(f"evt_u{RUN}", "customer.subscription.updated", sub2))
    st, b = call("GET", "/v1/billing", token=tok, team=team)
    check("cancel at period end is shown, plan kept", b["cancel_at_period_end"] is True and b["plan"]["id"] == "pro", b)
    webhook(ev(f"evt_d{RUN}", "customer.subscription.deleted", dict(sub, status="canceled")))
    st, b = call("GET", "/v1/billing", token=tok, team=team)
    check("deleted subscription: back to Free", b["plan"]["id"] == "free" and b["status"] == "canceled", b)
    check("an event for an unknown space is accepted and ignored", webhook(ev(f"evt_x{RUN}", "customer.subscription.updated", dict(sub, id="sub_nobody", customer="cus_nobody", metadata={})))[0] == 200)
    # a handler that fails must not leave the event marked as done, or Stripe's retry would be told "already handled"
    ghost = dict(sub, id=f"sub_ghost_{RUN}", customer=f"cus_ghost_{RUN}", metadata={"team_id": "00000000-0000-0000-0000-0000000000aa"})
    st, _ = webhook(ev(f"evt_ghost{RUN}", "customer.subscription.created", ghost))
    check("webhook: a failing event answers an error so the provider retries", st >= 500, st)
    check("webhook: ...and is not remembered as handled", sql(f"select count(*) from billing_events where id='evt_ghost{RUN}'") == "0")
    # a plan switch by price id
    sub3 = dict(sub, id=f"sub3_{RUN}", items={"data": [{"price": {"id": "price_team_local"}}]})
    webhook(ev(f"evt_t{RUN}", "customer.subscription.updated", sub3))
    check("upgrade to Team by price id", call("GET", "/v1/billing", token=tok, team=team)[1]["plan"]["id"] == "team")
    # a non-owner may read the plan but not change it
    check("usage ledger holds the item saves", sql(f"select count(*) from usage_events where team_id='{team}' and kind='item_saved'") == "4")
finally:
    sql(f"update plans set limits = '{orig}'::jsonb where id='free'")
    srv.shutdown()

print(f"\n{len(fails)} failed" if fails else "\nall passed")
sys.exit(1 if fails else 0)
