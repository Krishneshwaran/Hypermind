"""Retention housekeeping (maintenance.py): only expired things go; steps for missing tables are skipped."""

from hypermind_worker import maintenance


class Conn:
    def __init__(self, tables):
        self.tables, self.ran = tables, []

    class R:
        def __init__(self, rows=None, n=0): self.rows, self.rowcount = rows or [], n
        def fetchall(self): return self.rows

    def execute(self, sql, params=()):
        if "information_schema.tables" in sql:
            return self.R([{"t": t} for t in self.tables])
        self.ran.append(sql)
        return self.R(n=2)


def test_steps_only_for_tables_that_exist():
    c = Conn({"auth_tokens", "sessions"})
    out = maintenance.run(c)
    assert len(c.ran) == 2 and set(out) == {"spent or expired one-time tokens", "revoked or long-expired sessions"}


def test_every_step_is_bounded_by_time_and_never_touches_saved_content():
    for label, sql in maintenance.STEPS:
        assert "interval" in sql, label
        assert not any(t in sql for t in ("FROM items", "FROM chunks", "FROM images", "UPDATE items", "FROM users")), label
