"""jobs.store against a fake database at each schema level: placeholders match parameters, kinds and
types fall back on older schemas, team_id is in every statement, files go to storage."""

from datetime import datetime, timezone
from pathlib import Path

import pytest

from hypermind_worker import jobs, pipeline, storage
from hypermind_worker.extract import Extracted, Part
from hypermind_worker.frames import KeyFrame


class Row(dict):
    pass


class FakeConn:
    def __init__(self):
        self.calls: list[tuple[str, tuple]] = []
        self.n = 0

    def transaction(self):
        class T:
            def __enter__(s):
                return s

            def __exit__(s, *a):
                return False

        return T()

    def execute(self, sql, params=()):
        assert sql.count("%s") == len(params), sql
        self.calls.append((sql, params))
        self.n += 1
        outer = self

        class Cur:
            def fetchone(s):
                return Row(id=outer.n, k=None)

            def fetchall(s):
                return []

            def __iter__(s):
                return iter([])

        return Cur()


class FakeQdrant:
    def __init__(self):
        self.upserts = {}

    def delete(self, col, points_selector, wait):
        assert points_selector.filter.must[0].key == "team_id"

    def upsert(self, col, wait, points):
        self.upserts[col] = points


class FakeEmbedder:
    def embed_documents(self, texts):
        return [[0.1] * 4 for _ in texts]

    def embed_images(self, paths):
        return [[0.2] * 4 for _ in paths]


ITEM = {"team_id": "t1", "id": "i1", "tags": ["a"], "note": None, "shared_text": None, "source_kind": "url",
        "saved_by": "u", "created_at": datetime(2026, 12, 1, tzinfo=timezone.utc)}


def ex(tmp_path: Path) -> Extracted:
    f = tmp_path / "f.webp"
    f.write_bytes(b"x")
    return Extracted("audio", "T", "A", "2026-12-01T10:00:00+00:00",
                     [Part("segment", "Said: hi", None, 0, 1000, "Speaker 1"), Part("summary", "S")],
                     frames=[KeyFrame(0, f, 1, 1, True, "ocr")], source_meta={"hashtags": ["x"], "has_music": True},
                     card={"summary": "S"}, summary="S", raw={"a": 1}, cover=f)


@pytest.mark.parametrize("level", [6, 7, 8])
def test_store_each_schema_level(monkeypatch, tmp_path, level):
    monkeypatch.setattr(pipeline, "_schema_cache", level)
    uploads = []
    monkeypatch.setattr(storage, "enabled", lambda: True)
    monkeypatch.setattr(storage, "upload", lambda key, path, ct="image/jpeg": uploads.append((key, ct)))
    monkeypatch.setattr(storage, "upload_bytes", lambda key, data, ct="application/json": uploads.append((key, ct)))
    monkeypatch.setattr(storage, "delete", lambda keys: None)
    conn, q = FakeConn(), FakeQdrant()
    n = jobs.store(conn, q, FakeEmbedder(), ITEM, ex(tmp_path), "https://x.dev/a")
    assert n == 3  # segment, summary, metadata
    for sql, params in conn.calls:
        assert "team_id" in sql, sql
    kinds = [p[3] for s, p in conn.calls if s.startswith("INSERT INTO chunks")]
    assert kinds == (["segment", "summary", "metadata"] if level == 8 else ["transcript", "body", "metadata"])
    update = next(p for s, p in conn.calls if s.lstrip().startswith("UPDATE items SET type"))
    assert update[0] == ("audio" if level == 8 else "page")
    assert any(ct == "image/webp" for _, ct in uploads) and any(ct == "application/json" for _, ct in uploads)
    payload = q.upserts[jobs.CHUNKS][0].payload
    assert payload["team_id"] == "t1" and payload["hashtags"] == ["x"] and payload["has_music"] is True
    assert payload["speaker"] == "Speaker 1" and payload["published_ts"] > 0
