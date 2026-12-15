#!/usr/bin/env python3
"""Sign in with Google and GitHub (docs/18 section 8.1) against a local stand-in for the providers. Checks PKCE end to end
(the stand-in recomputes the challenge from the verifier it receives), one-use state, linking by verified email only, and the
takeover defence for an unverified pre-registered account. The API must run with the OAUTH_* settings in run_all.sh."""
import base64, hashlib, hmac, json, os, struct, subprocess, sys, threading, time, urllib.error, urllib.parse, urllib.request
from http.server import BaseHTTPRequestHandler, HTTPServer

API = os.environ.get("HM_API", "http://127.0.0.1:8080")
DB = os.environ["DATABASE_URL"]
RUN = str(int(time.time()))
PW = "correct horse battery staple"
challenges = {}   # state -> challenge, from the authorize URLs we were handed
verifiers = {}    # code -> verifier the API sent to the token endpoint
people = {}       # access token -> profile the "provider" returns


class Provider(BaseHTTPRequestHandler):
    def _json(self, obj, code=200):
        b = json.dumps(obj).encode(); self.send_response(code); self.send_header("Content-Type", "application/json"); self.send_header("Content-Length", str(len(b))); self.end_headers(); self.wfile.write(b)

    def do_POST(self):
        form = dict(urllib.parse.parse_qsl(self.rfile.read(int(self.headers["Content-Length"])).decode()))
        code = form.get("code", "")
        verifiers[code] = form.get("code_verifier")
        if form.get("client_secret") not in ("gsec", "hsec") or not code.startswith("good-"):
            return self._json({"error": "invalid_grant"}, 400)
        self._json({"access_token": "tok-" + code, "token_type": "bearer"})

    def do_GET(self):
        tok = (self.headers.get("Authorization") or "").replace("Bearer ", "")
        who = people.get(tok)
        if not who: return self._json({"error": "bad token"}, 401)
        if self.path.startswith("/emails"): return self._json(who["emails"])
        self._json(who["profile"])

    def log_message(self, *a): pass


srv = HTTPServer(("127.0.0.1", 5057), Provider); threading.Thread(target=srv.serve_forever, daemon=True).start()


def sql(q): return subprocess.run(["psql", DB, "-Atc", q], capture_output=True, text=True, check=True).stdout.strip()


def call(method, path, body=None, token=None):
    req = urllib.request.Request(API + path, method=method, data=json.dumps(body).encode() if body is not None else None)
    req.add_header("Content-Type", "application/json")
    if token: req.add_header("Authorization", f"Bearer {token}")
    try:
        with urllib.request.urlopen(req, timeout=60) as r:
            b = r.read(); return r.status, (json.loads(b) if b else None)
    except urllib.error.HTTPError as e:
        b = e.read()
        try: return e.code, json.loads(b)
        except Exception: return e.code, None


def totp(secret_b32, off=0):
    key = base64.b32decode(secret_b32 + "=" * (-len(secret_b32) % 8)); h = hmac.new(key, struct.pack(">Q", int(time.time()) // 30 + off), hashlib.sha1).digest(); o = h[19] & 15
    return f"{(struct.unpack('>I', h[o:o + 4])[0] & 0x7fffffff) % 10**6:06d}"


fails = []
def check(name, ok, detail=""):
    print(("PASS " if ok else "FAIL ") + name + (f"  [{detail}]" if detail and not ok else ""))
    if not ok: fails.append(name)


def begin(provider):
    st, r = call("GET", f"/v1/auth/oauth/{provider}/start")
    q = dict(urllib.parse.parse_qsl(urllib.parse.urlparse(r["url"]).query))
    challenges[q["state"]] = q["code_challenge"]
    return st, q


def sign_in(provider, code, state=None, mfa=None, **kw):
    st, q = begin(provider) if state is None else (200, {"state": state})
    body = {"code": code, "state": q["state"]}
    if mfa: body["mfa_code"] = mfa
    return call("POST", f"/v1/auth/oauth/{provider}/callback", body), q["state"]


def google(sub, email, verified=True, name="Gina Google"):
    people["tok-good-" + sub] = {"profile": {"sub": sub, "email": email, "email_verified": verified, "name": name}, "emails": []}
    return "good-" + sub


def github(uid, login, emails):
    people["tok-good-gh" + uid] = {"profile": {"id": int(uid), "login": login, "name": None}, "emails": emails}
    return "good-gh" + uid


st, r = call("GET", "/v1/auth/oauth/providers")
check("providers: google and github are configured", [p["id"] for p in r["providers"]] == ["google", "github"], r)
st, q = begin("google")
check("start: authorize URL has state, S256 challenge and the exact redirect", q["code_challenge_method"] == "S256" and q["redirect_uri"].endswith("/auth/callback/google") and len(q["state"]) >= 40 and q["client_id"] == "gid", q)
check("start: unknown provider is 404", call("GET", "/v1/auth/oauth/facebook/start")[0] == 404)

# new account through Google
gmail = f"gina-{RUN}@example.com"
(st, r), state = sign_in("google", google(f"g{RUN}", gmail))
check("google: a new person gets an account and a session", st == 200 and r["created"] is True and r["token"].startswith("hs_") and r["email_verified"] is True, (st, r))
check("PKCE: the verifier sent to the provider matches the challenge in the URL", hashlib.sha256(verifiers[f"good-g{RUN}"].encode()).digest() == base64.urlsafe_b64decode(challenges[state] + "==="), "mismatch")
tok = r["token"]; uid = r["user"]["user_id"]
st, me = call("GET", "/v1/me", token=tok)
check("google: email confirmed and a private space exists", me["email"] == gmail and me["email_verified"] is True and any(t["kind"] == "personal" for t in me["teams"]), me)
(st, r), _ = sign_in("google", google(f"g{RUN}", gmail))
check("google: signing in again finds the same account", st == 200 and r["created"] is False and r["user"]["user_id"] == uid, r)
(st, r), _ = sign_in("google", "good-unused-code", state=state)
check("state: a used state is refused (replay)", st == 400 and r["error"]["code"] == "oauth_failed", (st, r))
(st, r), _ = sign_in("google", "x", state="never-issued")
check("state: an invented state is refused", st == 400, (st, r))
(st, r), _ = sign_in("google", "bad-code")
check("provider refusing the code is a clear 400, not a 500", st == 400 and r["error"]["code"] == "oauth_failed", (st, r))
(st, r), _ = sign_in("google", google(f"gu{RUN}", f"unverified-{RUN}@example.com", verified=False))
check("an unverified provider email is never accepted", st == 400, (st, r))

# linking by verified email: an existing password account
pe = f"pat-{RUN}@example.com"
st, s = call("POST", "/v1/auth/signup", {"email": pe, "password": PW, "display_name": "Pat"})
sql(f"update users set email_verified_at = now() where lower(email)='{pe}'")
(st, r), _ = sign_in("google", google(f"gp{RUN}", pe))
check("link: a verified password account with the same email is linked, not duplicated", st == 200 and r["created"] is False and r["user"]["user_id"] == s["user"]["user_id"], (st, r))
check("link: the identity row exists", sql(f"select count(*) from oauth_identities where user_id='{s['user']['user_id']}'") == "1")

# takeover defence: a squatter registered the victim's address and never verified it
ve = f"victim-{RUN}@example.com"
st, sq = call("POST", "/v1/auth/signup", {"email": ve, "password": PW, "display_name": "Squatter"})
squat = sq["token"]
check("squatter has a working session first", call("GET", "/v1/me", token=squat)[0] == 200)
(st, r), _ = sign_in("google", google(f"gv{RUN}", ve, name="Real Victim"))
check("takeover: the real owner signs in with Google", st == 200 and r["user"]["user_id"] == sq["user"]["user_id"], (st, r))
check("takeover: the squatter's session is dead", call("GET", "/v1/me", token=squat)[0] == 401)
check("takeover: the squatter's password no longer works", call("POST", "/v1/auth/login", {"email": ve, "password": PW})[0] == 401)

# two-factor still applies
me_tok = tok
st, setup = call("POST", "/v1/auth/mfa/setup", token=me_tok)
call("POST", "/v1/auth/mfa/enable", {"code": totp(setup["secret"])}, me_tok)
(st, r), _ = sign_in("google", google(f"g{RUN}", gmail))
check("mfa: an account with two-factor asks for the code even via Google", st == 401 and r["error"]["code"] == "mfa_required", (st, r))
(st, r), _ = sign_in("google", google(f"g{RUN}", gmail), mfa=totp(setup["secret"], 1))
check("mfa: the code lets it through", st == 200, (st, r))

# GitHub: primary verified email
ghe = f"hub-{RUN}@example.com"
code = github(f"7{RUN[-6:]}", "octocat", [{"email": f"other-{RUN}@example.com", "primary": False, "verified": True}, {"email": ghe, "primary": True, "verified": True}])
(st, r), _ = sign_in("github", code)
check("github: uses the primary verified email", st == 200 and r["user"]["email"] == ghe and r["created"] is True, (st, r))
code = github(f"8{RUN[-6:]}", "nomail", [{"email": f"no-{RUN}@example.com", "primary": True, "verified": False}])
(st, r), _ = sign_in("github", code)
check("github: no verified email, no account", st == 400, (st, r))
check("audit: sign-ups and logins through providers are recorded", int(sql("select count(*) from audit_log where action in ('signup_oauth','login_oauth')")) >= 4)
srv.shutdown()
print(f"\n{len(fails)} failed" if fails else "\nall passed")
sys.exit(1 if fails else 0)
