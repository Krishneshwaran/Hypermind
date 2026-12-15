"""Plan quotas for the work only the worker can measure (docs/18 section 8.3, 8.5): minutes of video and audio, and
picture descriptions. The API enforces the rest (saves, files, questions, members, lookups) and shares the same
tables: `plans.limits`, `subscriptions`, `usage_events`. Before migration 0012 this module does nothing.

The rules here mirror `services/api/src/billing.rs`: a space is on its paid plan while the subscription is active or
trialing, or past due for less than 7 days; otherwise it is on the free plan. The month is the subscription's period,
or the calendar month (UTC) on the free plan.
"""

from __future__ import annotations

import logging
from datetime import datetime, timedelta, timezone

import psycopg
from psycopg.types.json import Json

log = logging.getLogger("hypermind.usage")
GRACE = timedelta(days=7)
_has_tables: bool | None = None


class QuotaExceeded(Exception):
    """A plan limit is used up. `user_message` is safe to show to the person."""

    def __init__(self, user_message: str):
        super().__init__(user_message)
        self.user_message = user_message


def enabled(conn: psycopg.Connection) -> bool:
    global _has_tables
    if _has_tables is None:
        _has_tables = conn.execute("SELECT to_regclass('public.usage_events') IS NOT NULL AS t").fetchone()["t"]
    return _has_tables


def calendar_month(now: datetime) -> tuple[datetime, datetime]:
    start = datetime(now.year, now.month, 1, tzinfo=timezone.utc)
    end = datetime(now.year + (now.month == 12), now.month % 12 + 1, 1, tzinfo=timezone.utc)
    return start, end


def _plan(conn: psycopg.Connection, team: str, now: datetime) -> tuple[str, str, dict, datetime, datetime]:
    row = conn.execute(
        "SELECT p.id, p.name, p.limits, s.status, s.current_period_start AS ps, s.current_period_end AS pe, s.past_due_since "
        "FROM teams t LEFT JOIN subscriptions s ON s.team_id = t.id LEFT JOIN plans p ON p.id = COALESCE(s.plan_id, 'free') "
        "WHERE t.id = %s", (team,)).fetchone()
    status = row["status"] if row else None
    paid = status is None or status in ("active", "trialing") or (
        status == "past_due" and (row["past_due_since"] is None or now - row["past_due_since"] < GRACE))
    if not row or not paid:
        row = conn.execute("SELECT id, name, limits, NULL AS ps, NULL AS pe FROM plans WHERE id = 'free'").fetchone()
    start, end = (row["ps"], row["pe"]) if (paid and row["id"] != "free" and row["ps"] and row["pe"]) else calendar_month(now)
    return row["id"], row["name"], row["limits"], start, end


def used(conn: psycopg.Connection, team: str, kind: str, start: datetime, end: datetime) -> float:
    return float(conn.execute(
        "SELECT COALESCE(sum(quantity), 0)::float8 AS n FROM usage_events "
        "WHERE team_id = %s AND kind = %s AND occurred_at >= %s AND occurred_at < %s", (team, kind, start, end)).fetchone()["n"])


def check_video_minutes(conn: psycopg.Connection, team: str, now: datetime | None = None) -> None:
    """Raises QuotaExceeded if the month's video and audio minutes are already used up."""
    if not enabled(conn):
        return
    now = now or datetime.now(timezone.utc)
    plan_id, plan_name, limits, start, end = _plan(conn, team, now)
    limit = (limits or {}).get("video_minutes_per_month", -1)
    if limit is None or limit < 0:
        return
    u = used(conn, team, "video_minutes", start, end)
    if u >= limit:
        raise QuotaExceeded(
            f"Your {plan_name} plan includes {limit} minutes of video and audio a month and they are used up. "
            f"Upgrade, or retry after {end.strftime('%-d %B')}.")


def record(conn: psycopg.Connection, team: str, kind: str, quantity: float, item_id: str | None = None,
           user_id: str | None = None, meta: dict | None = None) -> None:
    """Writes one row of the usage ledger. Never raises: a lost row must not fail an item."""
    try:
        if enabled(conn):
            conn.execute("INSERT INTO usage_events (team_id, user_id, kind, quantity, item_id, meta) VALUES (%s, %s, %s, %s, %s, %s)",
                         (team, user_id, kind, quantity, item_id, Json(meta or {})))
    except Exception:  # noqa: BLE001
        log.warning("usage event not recorded", exc_info=True)
