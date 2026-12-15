#!/usr/bin/env python3
"""Applies db/migrations/*.sql through Neon's HTTPS SQL endpoint, for machines that cannot open a Postgres connection
(for example a locked-down CI runner or the sandbox this was written in). Same rules as tools/migrate.ts: files in name
order, each in ONE transaction together with its schema_migrations row, an edited already-applied file is refused.

  DATABASE_URL=postgresql://... python3 tools/migrate_http.py            # list what is pending (changes nothing)
  DATABASE_URL=postgresql://... python3 tools/migrate_http.py --apply    # apply it

Also: --local runs the same statements through psycopg against DATABASE_URL, to prove that the splitter gives exactly the
same schema as `psql -f` (tests/test in tools/e2e: see the run in docs/work-log.md).
Only additive migrations should ever be run this way against a database that holds real data: take a backup first.
"""
import hashlib, json, os, re, sys, urllib.parse, urllib.request
from pathlib import Path

DIR = Path(__file__).resolve().parent.parent / "db" / "migrations"


def split_sql(text: str) -> list[str]:
    """Statements separated by `;` outside strings, dollar quotes and comments. Comments are dropped."""
    out, buf, i, n = [], [], 0, len(text)
    while i < n:
        c = text[i]
        if c == "-" and text.startswith("--", i):
            j = text.find("\n", i)
            i = n if j < 0 else j  # keep the newline
        elif c == "/" and text.startswith("/*", i):
            j = text.find("*/", i + 2)
            i = n if j < 0 else j + 2
        elif c == "'":
            j = i + 1
            while j < n:
                if text[j] == "'" and text[j + 1:j + 2] == "'":
                    j += 2
                elif text[j] == "'":
                    break
                else:
                    j += 1
            buf.append(text[i:j + 1]); i = j + 1
        elif c == "$":
            m = re.match(r"\$([A-Za-z_]*)\$", text[i:])
            if m:
                tag = m.group(0); j = text.find(tag, i + len(tag))
                j = n if j < 0 else j + len(tag)
                buf.append(text[i:j]); i = j
            else:
                buf.append(c); i += 1
        elif c == ";":
            s = "".join(buf).strip()
            if s: out.append(s)
            buf = []; i += 1
        else:
            buf.append(c); i += 1
    s = "".join(buf).strip()
    if s: out.append(s)
    return out


def neon(url: str):
    u = urllib.parse.urlparse(url)
    host = u.hostname
    # strip options the HTTP endpoint does not take
    clean = re.sub(r"[?&]channel_binding=\w+", "", url)

    def run(queries: list[str]):
        body = json.dumps({"queries": [{"query": q, "params": []} for q in queries]}).encode()
        req = urllib.request.Request(f"https://{host}/sql", data=body, method="POST", headers={
            "Content-Type": "application/json", "Neon-Connection-String": clean, "Neon-Batch-Isolation-Level": "Serializable"})
        try:
            with urllib.request.urlopen(req, timeout=300) as r:
                return json.loads(r.read())
        except urllib.error.HTTPError as e:
            msg = re.sub(r"postgres(ql)?://\S+", "<database url>", e.read().decode()[:600])
            raise SystemExit(f"database refused the request ({e.code}): {msg}")

    def one(q):
        r = run([q]); res = r["results"][0] if "results" in r else r
        return res.get("rows", [])

    return run, one


def local(url: str):
    import psycopg
    conn = psycopg.connect(url, autocommit=False)

    def run(queries):
        try:
            for q in queries:
                conn.execute(q)
            conn.commit()
        except Exception:
            conn.rollback(); raise

    def one(q):
        cur = conn.execute(q); rows = cur.fetchall(); conn.commit()
        cols = [d.name for d in cur.description] if cur.description else []
        return [dict(zip(cols, r)) for r in rows]

    return run, one


def main():
    url = os.environ.get("DATABASE_URL") or sys.exit("DATABASE_URL is not set")
    apply = "--apply" in sys.argv
    run, one = (local if "--local" in sys.argv else neon)(url)
    run(["CREATE TABLE IF NOT EXISTS schema_migrations (filename text PRIMARY KEY, sha256 text NOT NULL, applied_at timestamptz NOT NULL DEFAULT now())"])
    applied = {r["filename"]: r["sha256"] for r in one("SELECT filename, sha256 FROM schema_migrations")}
    pending = []
    for f in sorted(p for p in DIR.iterdir() if re.match(r"\d{4}_.+\.sql$", p.name)):
        raw = f.read_bytes()
        sha_lf = hashlib.sha256(raw.replace(b"\r\n", b"\n")).hexdigest()
        sha_crlf = hashlib.sha256(raw.replace(b"\r\n", b"\n").replace(b"\n", b"\r\n")).hexdigest()
        prev = applied.get(f.name)
        if prev:
            if prev not in (sha_lf, sha_crlf):
                sys.exit(f"{f.name} was changed after it was applied (database {prev[:12]}, file {sha_lf[:12]}); add a new migration instead")
            continue
        pending.append((f, raw.decode(), sha_lf))
    print(f"applied already: {len(applied)}; pending: {[p[0].name for p in pending] or 'none'}")
    for f, text, sha in pending:
        stmts = split_sql(text)
        print(f"  {f.name}: {len(stmts)} statements")
        if apply:
            run(stmts + [f"INSERT INTO schema_migrations (filename, sha256) VALUES ('{f.name}', '{sha}')"])
            print(f"  applied {f.name}")
    if pending and not apply:
        print("nothing changed; run again with --apply")


if __name__ == "__main__":
    main()
