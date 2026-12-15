"""Plan quotas in the worker (usage.py): calendar months, and the rules that mirror the API's billing.rs."""

from datetime import datetime, timezone

from hypermind_worker import usage


def test_calendar_month_boundaries():
    a, b = usage.calendar_month(datetime(2026, 12, 15, 12, tzinfo=timezone.utc))
    assert (a, b) == (datetime(2026, 12, 1, tzinfo=timezone.utc), datetime(2027, 1, 1, tzinfo=timezone.utc))
    a, b = usage.calendar_month(datetime(2026, 2, 28, 23, 59, tzinfo=timezone.utc))
    assert (a, b) == (datetime(2026, 2, 1, tzinfo=timezone.utc), datetime(2026, 3, 1, tzinfo=timezone.utc))


def test_quota_exceeded_carries_a_safe_message():
    e = usage.QuotaExceeded("Your Free plan includes 10 minutes")
    assert e.user_message.startswith("Your Free plan") and str(e) == e.user_message


class FakeConn:
    """Answers the few queries usage.py makes, from canned rows."""

    def __init__(self, limit, used, status=None, past_due_days=None):
        self.limit, self.used_minutes, self.status, self.past_due_days = limit, used, status, past_due_days
        self.inserted = []

    class _R:
        def __init__(self, row): self.row = row
        def fetchone(self): return self.row

    def execute(self, sql, params=()):
        from datetime import timedelta
        if "to_regclass" in sql:
            return self._R({"t": True})
        if "FROM teams t LEFT JOIN subscriptions" in sql:
            pdue = datetime.now(timezone.utc) - timedelta(days=self.past_due_days) if self.past_due_days is not None else None
            return self._R({"id": "pro" if self.status else "free", "name": "Pro" if self.status else "Free",
                            "limits": {"video_minutes_per_month": self.limit}, "status": self.status, "ps": None, "pe": None,
                            "past_due_since": pdue})
        if "FROM plans WHERE id = 'free'" in sql:
            return self._R({"id": "free", "name": "Free", "limits": {"video_minutes_per_month": 10}, "ps": None, "pe": None})
        if "FROM usage_events" in sql:
            return self._R({"n": self.used_minutes})
        if sql.startswith("INSERT INTO usage_events"):
            self.inserted.append(params)
            return self._R(None)
        raise AssertionError(sql)


def test_check_video_minutes(monkeypatch):
    monkeypatch.setattr(usage, "_has_tables", None)
    usage.check_video_minutes(FakeConn(limit=10, used=9.9), "t")  # still room
    import pytest
    with pytest.raises(usage.QuotaExceeded) as e:
        usage.check_video_minutes(FakeConn(limit=10, used=10.0), "t")
    assert "10 minutes" in e.value.user_message and "Free" in e.value.user_message
    usage.check_video_minutes(FakeConn(limit=-1, used=99999), "t")  # unlimited
    # past due for 8 days: back on the free plan (limit 10)
    with pytest.raises(usage.QuotaExceeded):
        usage.check_video_minutes(FakeConn(limit=1200, used=50, status="past_due", past_due_days=8), "t")
    usage.check_video_minutes(FakeConn(limit=1200, used=50, status="past_due", past_due_days=3), "t")  # grace


def test_record_never_raises(monkeypatch):
    monkeypatch.setattr(usage, "_has_tables", True)
    c = FakeConn(10, 0)
    usage.record(c, "t", "video_minutes", 1.5, "i")
    assert c.inserted and c.inserted[0][2] == "video_minutes"

    class Boom:
        def execute(self, *a, **k):
            raise RuntimeError("db down")

    usage.record(Boom(), "t", "video_minutes", 1)  # must not raise
