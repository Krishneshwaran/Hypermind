"""Housekeeping that keeps personal data from piling up (docs/legal/data-retention.md). Runs hourly from the job loop.

Everything here only removes data that has no further use: spent or expired tokens, revoked and long-expired
sessions, old email bodies, finished invitations, old webhook payloads. Saved content is never touched.
"""

from __future__ import annotations

import logging

import psycopg

log = logging.getLogger("hypermind.maintenance")

# (label, SQL). Table names are constants. Each statement is idempotent and bounded in what it can match.
STEPS: list[tuple[str, str]] = [
    ("spent or expired one-time tokens", "DELETE FROM auth_tokens WHERE (used_at IS NOT NULL AND used_at < now() - interval '7 days') OR expires_at < now() - interval '7 days'"),
    ("revoked or long-expired sessions", "DELETE FROM sessions WHERE (revoked_at IS NOT NULL AND revoked_at < now() - interval '30 days') OR expires_at < now() - interval '30 days'"),
    ("old email bodies", "UPDATE email_outbox SET body = '[removed after 30 days]' WHERE created_at < now() - interval '30 days' AND body <> '[removed after 30 days]'"),
    ("old emails", "DELETE FROM email_outbox WHERE created_at < now() - interval '365 days'"),
    ("finished invitations", "DELETE FROM invites WHERE (used_at IS NOT NULL AND used_at < now() - interval '30 days') OR expires_at < now() - interval '30 days'"),
    ("old webhook payloads", "UPDATE billing_events SET payload = '{}' WHERE received_at < now() - interval '180 days' AND payload <> '{}'::jsonb"),
    ("expired sign-in attempts", "DELETE FROM oauth_states WHERE expires_at < now() - interval '1 hour'"),
    ("old audit entries", "DELETE FROM audit_log WHERE created_at < now() - interval '730 days'"),
    ("old usage rows", "DELETE FROM usage_events WHERE occurred_at < now() - interval '400 days'"),
]
_OPTIONAL = {"auth_tokens", "sessions", "email_outbox", "invites", "billing_events", "audit_log", "usage_events", "oauth_states"}


def run(conn: psycopg.Connection) -> dict[str, int]:
    """Runs every step whose table exists. Returns how many rows each touched."""
    present = {r["t"] for r in conn.execute(
        "SELECT table_name AS t FROM information_schema.tables WHERE table_schema = 'public' AND table_name = ANY(%s)",
        (sorted(_OPTIONAL),)).fetchall()}
    done: dict[str, int] = {}
    for label, sql in STEPS:
        table = sql.split("FROM ", 1)[1].split()[0] if sql.startswith("DELETE") else sql.split("UPDATE ", 1)[1].split()[0]
        if table not in present:
            continue
        try:
            n = conn.execute(sql).rowcount
        except psycopg.Error:
            log.exception("maintenance step failed: %s", label)
            continue
        if n:
            done[label] = n
    if done:
        log.info("maintenance removed: %s", done)
    return done
