#!/usr/bin/env python3
"""End-to-end check of accounts for strangers (docs/18 section 8.1): sign-up, email verification, password reset and
change, devices, two-factor, invitations, removal of members, account deletion, rate limits.

Needs a running local stack with migrations up to 0011 and EMAIL_PROVIDER=log (emails are read from email_outbox with
psql, so DATABASE_URL must be set). Creates throw-away accounts with random addresses.

  set -a; . ./.env; set +a; python3 tools/e2e/auth_flows.py
Restart the API between runs: the sign-up and login limits live in its memory, and the script deliberately trips them.
"""
import base64, hashlib, hmac, json, os, re, struct, subprocess, sys, time, urllib.error, urllib.request

API = os.environ.get("HM_API", "http://127.0.0.1:8080")
DB = os.environ["DATABASE_URL"]
RUN = str(int(time.time()))
PW = "correct horse battery staple"


def call(method, path, body=None, token=None, team=None):
    req = urllib.request.Request(API + path, method=method, data=json.dumps(body).encode() if body is not None else None)
    req.add_header("Content-Type", "application/json")
    if token:
        req.add_header("Authorization", f"Bearer {token}")
    if team:
        req.add_header("X-Team-Id", team)
    try:
        with urllib.request.urlopen(req, timeout=60) as r:
            b = r.read()
            return r.status, (json.loads(b) if b else None)
    except urllib.error.HTTPError as e:
        b = e.read()
        try:
            return e.code, json.loads(b)
        except Exception:
            return e.code, None


def sql(q):
    out = subprocess.run(["psql", DB, "-Atc", q], capture_output=True, text=True, check=True).stdout.strip()
    return out


def last_mail(to, kind):
    body = sql(f"select body from email_outbox where lower(to_email)='{to}' and kind='{kind}' order by created_at desc limit 1")
    return body


def token_from(body, key):
    m = re.search(key + r"=([A-Za-z0-9_]+)", body)
    return m.group(1) if m else None


def totp(secret_b32, step_offset=0):
    key = base64.b32decode(secret_b32 + "=" * (-len(secret_b32) % 8))
    counter = int(time.time()) // 30 + step_offset
    h = hmac.new(key, struct.pack(">Q", counter), hashlib.sha1).digest()
    off = h[19] & 15
    return f"{(struct.unpack('>I', h[off:off + 4])[0] & 0x7fffffff) % 10**6:06d}"


fails = []
def check(name, ok, detail=""):
    print(("PASS " if ok else "FAIL ") + name + (f"  [{detail}]" if detail and not ok else ""))
    if not ok:
        fails.append(name)


def signup(tag, password=PW, name="Test Person"):
    email = f"{tag}-{RUN}@example.com"
    st, r = call("POST", "/v1/auth/signup", {"email": email, "password": password, "display_name": name})
    return email, st, r


# 1. sign-up
email, st, a = signup("alice")
check("signup: 201 with a session", st == 201 and a["token"].startswith("hs_") and a["email_verified"] is False, (st, a))
tokA = a["token"]
st, me = call("GET", "/v1/me", token=tokA)
check("me: email, unverified, no mfa", me.get("email") == email and me.get("email_verified") is False and me.get("mfa_enabled") is False, me)
check("signup creates a private 'My mind' space", any(t["kind"] == "personal" and t["role"] == "owner" for t in me["teams"]), me["teams"])
st, r = call("POST", "/v1/auth/signup", {"email": email.upper(), "password": PW, "display_name": "Dup"})
check("signup: same email (any case) refused", st == 409 and r["error"]["code"] == "email_taken", (st, r))
for name, body in (("weak password", {"email": f"w-{RUN}@example.com", "password": "password123", "display_name": "W"}),
                   ("short password", {"email": f"s-{RUN}@example.com", "password": "short", "display_name": "S"}),
                   ("bad email", {"email": "not-an-email", "password": PW, "display_name": "B"}),
                   ("empty name", {"email": f"n-{RUN}@example.com", "password": PW, "display_name": " "})):
    st, r = call("POST", "/v1/auth/signup", body)
    check(f"signup: {name} refused", st == 400, (st, r))

# 2. verification
mail = last_mail(email, "verify_email")
vtoken = token_from(mail, "token")
check("verification email was recorded with a link", bool(vtoken) and vtoken.startswith("hv_"), mail[:200])
st, _ = call("POST", "/v1/auth/verify-email", {"token": "hv_wrong"})
check("verify: wrong token refused", st == 400)
st, _ = call("POST", "/v1/auth/verify-email", {"token": vtoken})
check("verify: right token accepted", st == 204, st)
st, me = call("GET", "/v1/me", token=tokA)
check("me: now verified", me.get("email_verified") is True, me)
st, _ = call("POST", "/v1/auth/verify-email", {"token": vtoken})
check("verify: token works once", st == 400)

# 3. password reset
st, _ = call("POST", "/v1/auth/forgot-password", {"email": f"nobody-{RUN}@example.com"})
check("forgot: unknown address still answers 202", st == 202, st)
check("forgot: ...and sends nothing", sql(f"select count(*) from email_outbox where to_email='nobody-{RUN}@example.com'") == "0")
st, _ = call("POST", "/v1/auth/forgot-password", {"email": email})
check("forgot: known address 202", st == 202)
rtoken = token_from(last_mail(email, "reset_password"), "token")
check("reset email has a token", bool(rtoken) and rtoken.startswith("hr_"))
st, r = call("POST", "/v1/auth/reset-password", {"token": rtoken, "new_password": "password123"})
check("reset: weak password refused (token not burned)", st == 400, (st, r))
NEW = "a brand new passphrase 2026"
st, _ = call("POST", "/v1/auth/reset-password", {"token": rtoken, "new_password": NEW})
check("reset: accepted", st == 204, st)
st, _ = call("GET", "/v1/me", token=tokA)
check("reset: signs every device out", st == 401, st)
st, _ = call("POST", "/v1/auth/reset-password", {"token": rtoken, "new_password": NEW + "x"})
check("reset: token works once", st == 400)
st, r = call("POST", "/v1/auth/login", {"email": email, "password": PW})
check("login: old password refused", st == 401)
st, r = call("POST", "/v1/auth/login", {"email": email, "password": NEW})
check("login: new password works", st == 200, (st, r))
tokA = r["token"]
check("password-changed notice was sent", sql(f"select count(*) from email_outbox where to_email='{email}' and kind='password_changed'") == "1")

# 4. change password + devices
st, r2 = call("POST", "/v1/auth/login", {"email": email, "password": NEW})
tokA2 = r2["token"]
st, lst = call("GET", "/v1/auth/sessions", token=tokA)
check("devices: both listed, one marked current", len(lst["sessions"]) == 2 and sum(1 for s in lst["sessions"] if s["current"]) == 1, lst)
other = next(s for s in lst["sessions"] if not s["current"])
st, _ = call("DELETE", f"/v1/auth/sessions/{other['id']}", token=tokA)
check("devices: revoke the other", st == 204, st)
st, _ = call("GET", "/v1/me", token=tokA2)
check("devices: revoked device is signed out", st == 401, st)
st, _ = call("DELETE", f"/v1/auth/sessions/{other['id']}", token=tokA)
check("devices: revoking twice is 404", st == 404, st)
st, r3 = call("POST", "/v1/auth/login", {"email": email, "password": NEW}); tokA3 = r3["token"]
st, _ = call("POST", "/v1/auth/change-password", {"current_password": "wrong password here", "new_password": NEW + "!"}, tokA)
check("change password: wrong current refused", st == 401, st)
NEW2 = NEW + " again"
st, _ = call("POST", "/v1/auth/change-password", {"current_password": NEW, "new_password": NEW2}, tokA)
check("change password: ok", st == 204, st)
st, _ = call("GET", "/v1/me", token=tokA3)
check("change password: other devices signed out", st == 401, st)
st, _ = call("GET", "/v1/me", token=tokA)
check("change password: this device stays in", st == 200, st)

# 5. two-factor
st, setup = call("POST", "/v1/auth/mfa/setup", token=tokA)
check("mfa: setup returns a secret and otpauth link", st == 200 and setup["otpauth_url"].startswith("otpauth://totp/"), (st, setup))
secret = setup["secret"]
st, r = call("POST", "/v1/auth/mfa/enable", {"code": "000000"}, tokA)
check("mfa: wrong code does not enable", st == 400, (st, r))
st, r = call("POST", "/v1/auth/mfa/enable", {"code": totp(secret)}, tokA)
check("mfa: right code enables, 10 recovery codes", st == 200 and len(r["recovery_codes"]) == 10, (st, r))
recovery = r["recovery_codes"]
st, r = call("POST", "/v1/auth/login", {"email": email, "password": NEW2})
check("login: password alone now says mfa_required", st == 401 and r["error"]["code"] == "mfa_required", (st, r))
st, r = call("POST", "/v1/auth/login", {"email": email, "password": NEW2, "code": totp(secret)})
check("login: the code just used to enable is a replay and is refused", st == 401 and r["error"]["code"] == "invalid_code", (st, r))
st, r = call("POST", "/v1/auth/login", {"email": email, "password": NEW2, "code": totp(secret, 1)})
check("login: the next code works", st == 200, (st, r))
st, r = call("POST", "/v1/auth/login", {"email": email, "password": NEW2, "code": totp(secret, 1)})
check("login: and works only once", st == 401, (st, r))
st, r = call("POST", "/v1/auth/login", {"email": email, "password": NEW2, "code": recovery[0]})
check("login: a recovery code works", st == 200, (st, r))
st, r = call("POST", "/v1/auth/login", {"email": email, "password": NEW2, "code": recovery[0]})
check("login: a recovery code works once", st == 401, (st, r))
st, r = call("GET", "/v1/auth/mfa", token=tokA)
check("mfa: status counts remaining recovery codes", r == {"enabled": True, "recovery_codes_left": 9}, r)
st, _ = call("POST", "/v1/auth/mfa/disable", {"password": "nope nope nope", "code": recovery[1]}, tokA)
check("mfa: disable needs the password", st == 401, st)
st, _ = call("POST", "/v1/auth/mfa/disable", {"password": NEW2, "code": recovery[1]}, tokA)
check("mfa: disable with password + recovery code", st == 204, st)
st, r = call("POST", "/v1/auth/login", {"email": email, "password": NEW2})
check("login: no code needed after disabling", st == 200, (st, r))
tokA = r["token"]

# 6. teams: invitations, members, removal
st, t = call("POST", "/v1/teams", {"name": f"Crew {RUN}", "display_name": "Alice"}, tokA)
team = t["team"]["id"]
bemail, st, b = signup("bob", name="Bob")
tokB = b["token"]
st, inv = call("POST", f"/v1/teams/{team}/invites", {}, tokB)
check("invite: a non-member cannot create one", st == 403, (st, inv))
st, inv = call("POST", f"/v1/teams/{team}/invites", {"email": bemail}, tokA)
check("invite: owner creates a link", st == 201 and inv["url"].endswith("/join/" + inv["code"]), (st, inv))
check("invite: emailed", "/join/" in last_mail(bemail, "team_invite"))
st, _ = call("GET", "/v1/items", token=tokB, team=team)
check("before joining Bob cannot read the team", st == 403, st)
st, r = call("POST", "/v1/invites/wrongwrongwrongwrongwrong/accept", token=tokB)
check("invite: wrong code refused", st == 400, (st, r))
st, r = call("POST", f"/v1/invites/{inv['code']}/accept", token=tokB)
check("invite: Bob joins as member", st == 200 and r["team"]["role"] == "member", (st, r))
st, r = call("POST", f"/v1/invites/{inv['code']}/accept", token=tokB)
check("invite: single use", st == 400, (st, r))
st, _ = call("GET", "/v1/items", token=tokB, team=team)
check("after joining Bob can read the team", st == 200, st)
st, mem = call("GET", f"/v1/teams/{team}/members", token=tokB)
check("members: both listed, owner first", [m["role"] for m in mem["members"]] == ["owner", "member"], mem)
st, _ = call("POST", f"/v1/teams/{team}/invites", {}, tokB)
check("invite: members cannot invite", st == 403, st)
st, _ = call("DELETE", f"/v1/teams/{team}/members/{t['team']['id']}", token=tokB)
check("remove: a member cannot remove others", st in (403, 404), st)
aid = me["user_id"]
st, r = call("DELETE", f"/v1/teams/{team}/members/{aid}", token=tokA)
check("remove: the last owner cannot leave", st == 409 and r["error"]["code"] == "last_owner", (st, r))
st, _ = call("PATCH", f"/v1/teams/{team}/members/{b['user']['user_id']}", {"role": "owner"}, tokA)
check("roles: make Bob an owner", st == 204, st)
st, _ = call("PATCH", f"/v1/teams/{team}/members/{b['user']['user_id']}", {"role": "member"}, tokB)
check("roles: an owner can demote another owner", st == 204, st)
st, _ = call("DELETE", f"/v1/teams/{team}/members/{b['user']['user_id']}", token=tokA)
check("remove: owner removes Bob", st == 204, st)
st, _ = call("GET", "/v1/items", token=tokB, team=team)
check("remove: Bob loses access at once", st == 403, st)

# 7. delete account
b_team = next(t["id"] for t in call("GET", "/v1/me", token=tokB)[1]["teams"] if t["kind"] == "personal")
call("POST", "/v1/items", {"text": "a private note that must disappear with the account"}, tokB, team=b_team)
st, _ = call("DELETE", "/v1/me", {"password": "not the password", "confirm": "delete my account"}, tokB)
check("delete: wrong password refused", st == 401, st)
st, _ = call("DELETE", "/v1/me", {"password": PW, "confirm": "yes"}, tokB)
check("delete: confirmation phrase required", st == 400, st)
bid = b["user"]["user_id"]
items_before = sql(f"select count(*) from items where team_id='{b_team}'")
st, _ = call("DELETE", "/v1/me", {"password": PW, "confirm": "delete my account"}, tokB)
check("delete: Bob's account is erased", st == 204, st)
check("delete: the private note went with it", items_before == "1" and sql(f"select count(*) from items where team_id='{b_team}'") == "0")
check("delete: user and space rows are gone", sql(f"select count(*) from users where id='{bid}'") == "0" and sql(f"select count(*) from teams where id='{b_team}'") == "0")
st, _ = call("GET", "/v1/me", token=tokB)
check("delete: the old session is dead", st == 401, st)
st, _ = call("DELETE", "/v1/me", {"password": NEW2, "confirm": "delete my account"}, tokA)
check("delete: refused while owning a team others use... (Bob left, so allowed)", st == 204, st)

# 8. rate limits
codes = []
for i in range(12):
    st, _ = call("POST", "/v1/auth/signup", {"email": f"rl{i}-{RUN}@example.com", "password": PW, "display_name": "R"})
    codes.append(st)
check("signup: a burst from one network gets 429", 429 in codes, codes)
em = f"lock-{RUN}@example.com"
call("POST", "/v1/auth/signup", {"email": em, "password": PW, "display_name": "L"})
res = [call("POST", "/v1/auth/login", {"email": em, "password": "bad bad bad bad"})[0] for _ in range(12)]
check("login: repeated wrong passwords get locked out", res[-1] == 429 and res[0] == 401, res)

print(f"\n{len(fails)} failed" if fails else "\nall passed")
sys.exit(1 if fails else 0)
