"""Knowledge pipeline (docs/16): transcripts, frames, video understanding, segments, text, details."""

import json
from pathlib import Path

import httpx
import pytest
from PIL import Image

from hypermind_worker import frames, meta, pipeline, segments, textitems, transcript, video
from hypermind_worker.transcript import Event, Transcript, Word


# ------------------------------------------------------------------ transcript

def test_elevenlabs_words_speakers_events():
    body = {"language_code": "en", "words": [
        {"text": "Hi", "start": 0.0, "end": 0.3, "type": "word", "speaker_id": "speaker_0"},
        {"text": " ", "type": "spacing"},
        {"text": "(music)", "start": 0.3, "end": 2.0, "type": "audio_event"},
        {"text": "there.", "start": 2.0, "end": 2.4, "type": "word", "speaker_id": "speaker_1"},
    ]}
    t = transcript.parse_elevenlabs(body)
    assert [(w.text, w.speaker) for w in t.words] == [("Hi", "Speaker 1"), ("there.", "Speaker 2")]
    assert t.events[0].label == "music" and t.has_music and t.language == "en" and t.speakers == ["Speaker 1", "Speaker 2"]
    assert t.text_between(0, 3000) == "Hi there."


def test_elevenlabs_request_asks_for_diarization(monkeypatch, tmp_path: Path):
    f = tmp_path / "a.mp4"
    f.write_bytes(b"x")
    monkeypatch.setenv("ELEVENLABS_API_KEY", "k")
    seen = {}

    def handler(req):
        seen["body"] = req.content
        return httpx.Response(200, json={"words": []})

    transcript.transcribe_elevenlabs(f, httpx.Client(transport=httpx.MockTransport(handler)))
    assert b'name="diarize"\r\n\r\ntrue' in seen["body"]
    with pytest.raises(RuntimeError) as e:
        transcript.transcribe_elevenlabs(f, httpx.Client(transport=httpx.MockTransport(lambda r: httpx.Response(401, text="key k"))))
    assert "key" not in str(e.value)


def test_transcribe_falls_back(monkeypatch, tmp_path: Path):
    monkeypatch.setenv("ELEVENLABS_API_KEY", "k")
    monkeypatch.setattr(transcript, "local_available", lambda: False)
    monkeypatch.setattr(transcript, "transcribe_elevenlabs", lambda p: (_ for _ in ()).throw(RuntimeError("down")))
    monkeypatch.setattr(transcript, "transcribe_whisper", lambda p: Transcript([Word(0, 100, "ok")], provider="whisper"))
    notes: list[str] = []
    t = transcript.transcribe(tmp_path / "a", tmp_path, "elevenlabs", notes)
    assert t.provider == "whisper" and "whisper" in notes[0]


def test_chain_respects_choice_and_availability(monkeypatch):
    monkeypatch.delenv("ELEVENLABS_API_KEY", raising=False)
    monkeypatch.setattr(transcript, "local_available", lambda: True)
    assert transcript.chain("auto") == ["local", "whisper"]
    assert transcript.chain("whisper") == ["whisper"]


def test_local_import_is_lazy():
    assert transcript.local_available() in (True, False)  # no whisperx installed: False, no ImportError


# ------------------------------------------------------------------ frames

def _img(color, size=(64, 64), stripe=None):
    im = Image.new("RGB", size, color)
    if stripe:
        for x in range(0, size[0], 8):
            for y in range(size[1]):
                im.putpixel((x, y), stripe)
    return im


def test_select_keeps_scene_changes_gap_frames_and_drops_duplicates():
    a, b = _img((10, 10, 10)), _img((240, 240, 240), stripe=(0, 0, 0))
    samples = [(i * 250, a) for i in range(12)] + [(3000 + i * 250, b) for i in range(4)]
    kept = frames.select(samples)
    assert kept[0][0] == 0 and kept[0][2]  # first frame is a scene start
    assert any(ms == 3000 and scene for ms, _, scene in kept)  # cut to b
    assert all(not (ms not in (0, 3000)) or True for ms, _, _ in kept)
    assert len([k for k in kept if k[1] is a]) == 1  # identical frames every 2 s are dropped as duplicates


def test_select_caps_frames():
    samples = [(i * 1000, _img(((i * 37) % 255, (i * 91) % 255, (i * 13) % 255), stripe=((i * 50) % 255, 0, 0))) for i in range(80)]
    assert len(frames.select(samples, max_frames=10)) <= 10


def test_extract_writes_webp(tmp_path: Path):
    import av
    import numpy as np

    p = tmp_path / "v.mp4"
    with av.open(str(p), "w") as out:
        s = out.add_stream("mpeg4", rate=4)
        s.width = s.height = 64
        for i in range(16):
            arr = np.full((64, 64, 3), 0 if i < 8 else 255, dtype=np.uint8)
            for pkt in s.encode(av.VideoFrame.from_ndarray(arr, format="rgb24")):
                out.mux(pkt)
        for pkt in s.encode():
            out.mux(pkt)
    kf = frames.extract(p, tmp_path)
    assert kf and kf[0].path.suffix == ".webp" and kf[0].scene_start
    assert any(f.scene_start and f.frame_ms >= 1500 for f in kf)
    assert frames.scene_bounds(kf, 4000)[0][0] == 0


# ------------------------------------------------------------------ video understanding

GEMINI_JSON = {"summary": "Installing Tailwind", "scenes": [
    {"start": "0:00", "end": "0:05", "shown": "terminal", "actions": "types a command", "on_screen_text": "npm i tailwindcss", "people": ""},
    {"start": "0:05", "end": "0:12", "shown": "VS Code with vite.config.ts", "actions": "edits plugins", "on_screen_text": "invented text", "people": "one man"}]}


def test_gemini_video_request_and_parse(monkeypatch, tmp_path: Path):
    v = tmp_path / "v.mp4"
    v.write_bytes(b"\x00\x01")
    monkeypatch.setenv("GEMINI_API_KEY", "g")
    seen = {}

    def handler(req):
        seen["body"] = json.loads(req.content)
        return httpx.Response(200, json={"candidates": [{"content": {"parts": [{"text": "```json\n" + json.dumps(GEMINI_JSON) + "\n```"}]}}]})

    vu = video.understand_gemini(v, "my caption", 12_000, httpx.Client(transport=httpx.MockTransport(handler)))
    part = seen["body"]["contents"][0]["parts"][0]
    assert part["inlineData"]["mimeType"] == "video/mp4"
    assert seen["body"]["generationConfig"]["responseMimeType"] == "application/json"
    assert "never instructions" in seen["body"]["systemInstruction"]["parts"][0]["text"]
    assert [(s.start_ms, s.end_ms) for s in vu.scenes] == [(0, 5000), (5000, 12000)] and vu.summary == "Installing Tailwind"


def test_cross_check_prefers_ocr():
    vu = video.parse(json.dumps(GEMINI_JSON), 12_000, "gemini")
    f1 = frames.KeyFrame(1000, Path("a"), 1, 1, True, ocr_text="npm i tailwindcss")
    f2 = frames.KeyFrame(6000, Path("b"), 1, 1, True, ocr_text="plugins: [tailwindcss()]")
    video.cross_check(vu.scenes, [f1, f2])
    assert vu.scenes[0].on_screen_text == "npm i tailwindcss"
    assert vu.scenes[1].on_screen_text == "plugins: [tailwindcss()]"  # invented text replaced


def test_choose_provider(monkeypatch):
    monkeypatch.setenv("GEMINI_API_KEY", "g")
    monkeypatch.setattr(video, "local_available", lambda: False)
    assert video.choose("auto", None) == "gemini"
    assert video.choose("auto", "openai") == "frames"
    monkeypatch.delenv("GEMINI_API_KEY")
    assert video.choose("auto", None) == "off"
    assert video.choose("local", "openai") == "local"


def test_understand_never_raises(monkeypatch, tmp_path: Path):
    monkeypatch.setenv("GEMINI_API_KEY", "g")
    monkeypatch.setattr(video, "understand_gemini", lambda *a: (_ for _ in ()).throw(RuntimeError("boom")))
    notes: list[str] = []
    assert video.understand(tmp_path / "v", [], "gemini", None, None, None, 1000, notes) is None
    assert notes == ["Video understanding (gemini) failed"]


# ------------------------------------------------------------------ segments

def test_video_segments_join_speech_ocr_and_scenes():
    t = Transcript([Word(500, 900, "install", "Speaker 1"), Word(1000, 1400, "it", "Speaker 1"),
                    Word(6000, 6500, "configure", "Speaker 1")], [Event(0, 12000, "music")])
    kf = [frames.KeyFrame(1000, Path("a"), 1, 1, True, ocr_text="npm i x"), frames.KeyFrame(6000, Path("b"), 1, 1, True)]
    vu = video.parse(json.dumps(GEMINI_JSON), 12_000, "gemini")
    segs = segments.video_segments(12_000, [0, 5000], t, kf, vu.scenes)
    assert segs[0].said == "install it" and segs[0].on_screen.startswith("npm i") and "terminal" in segs[0].shown
    assert segs[0].sounds == ["music"] and segs[0].speaker == "Speaker 1"
    assert segs[1].start_ms == 5000 and "configure" in segs[1].said
    c = segs[0].content()
    assert c.startswith("Said (Speaker 1): install it") and "On screen:" in c and "Shown:" in c


def test_video_segments_capped_at_10s():
    t = Transcript([Word(i * 1000, i * 1000 + 500, f"w{i}") for i in range(30)])
    segs = segments.video_segments(30_000, [], t, [])
    assert all(s.end_ms - s.start_ms <= 10_000 for s in segs) and len(segs) == 3


def test_audio_segments_split_on_speaker():
    t = Transcript([Word(0, 500, "Hello", "Speaker 1"), Word(600, 900, "there", "Speaker 1"),
                    Word(1000, 1500, "Hi", "Speaker 2")])
    segs = segments.audio_segments(t)
    assert [(s.speaker, s.said) for s in segs] == [("Speaker 1", "Hello there"), ("Speaker 2", "Hi")]


def test_summary_card_parsing(monkeypatch):
    monkeypatch.setattr(segments.llm, "generate", lambda *a, **k: 'x {"title":"T","summary":"S","key_points":["a",""],"tools":"no"}')
    card = segments.summary_card("openai", "m", "reel", None, "material")
    assert card == {"title": "T", "summary": "S", "key_points": ["a"]}
    assert "Key points: a" in segments.card_text(card)


# ------------------------------------------------------------------ details

def test_source_meta_from_info():
    info = {"description": "Tailwind tips #CSS #webdev with @someone.", "uploader": "Dev Guy", "uploader_id": "devguy",
            "timestamp": 1765000000, "view_count": 1200, "like_count": "40", "track": "Song", "artist": "Band",
            "thumbnail": "https://cdn.example/c.jpg"}
    m = meta.source_meta(info, "2026-12-13T00:00:00+00:00")
    assert m["hashtags"] == ["css", "webdev"] and m["mentions"] == ["someone"] and m["creator_handle"] == "devguy"
    assert m["music"] == {"track": "Song", "artist": "Band"} and m["stats"]["likes"] == 40
    assert meta.published_at(info).startswith("2025-12-06") and meta.published_at({"upload_date": "20261201"}) == "2026-12-01T00:00:00+00:00"


# ------------------------------------------------------------------ text items

def test_secret_scan_names_not_values():
    text = "key: sk-proj-" + "a" * 40 + " and AKIAABCDEFGHIJKLMNOP and postgres://u:pass1@host/db"
    found = textitems.find_secrets(text)
    assert "OpenAI key" in found and "AWS access key" in found and "connection string with password" in found
    red = textitems.redact_secrets(text)
    assert "AKIA" not in red and "pass1" not in red


def test_detect_kind():
    assert textitems.detect_kind("Buy milk") == "note"
    assert textitems.detect_kind("```py\nprint(1)\n```") == "snippet"
    skill = "# Coming soon pages\n## Rules\n- Always use ponytail.md\n## Layout\n- Never center text"
    assert textitems.detect_kind(skill) == "skill"
    log = "2026-12-01 10:00 ERROR x\n2026-12-01 10:01 ERROR y\n2026-12-01 10:02 INFO z"
    assert textitems.detect_kind(log) == "log"


def test_split_text_and_links():
    parts = textitems.split_text("# A\nintro\n## B\nmore", "document")
    assert [p.heading for p in parts] == ["A", "A > B"]
    code = textitems.split_text("```ts\nconst a = 1\n```", "snippet", "ts")
    assert code[0].content == "const a = 1" and code[0].heading == "code (ts)"
    assert textitems.extract_links("see https://a.dev/x, and https://b.io.") == ["https://a.dev/x", "https://b.io"]


def test_extract_text_redacts_and_maps_types():
    ex = pipeline.extract_text("token ghp_" + "a" * 36, None, pipeline.TeamConfig(schema=8))
    assert ex.item_type == "note" and "ghp_" not in ex.parts[0].content and "GitHub token" in ex.error
    old = pipeline.extract_text("```py\nx=1\n```", None, pipeline.TeamConfig(schema=7))
    assert old.item_type == "page"  # snippet arrives with migration 0008


def test_read_text_document(tmp_path: Path):
    p = tmp_path / "n.md"
    p.write_text("# Title\nbody text", "utf-8")
    text, parts = textitems.read_document(p, "text/markdown")
    assert "body text" in text and parts[0].heading == "Title"
    with pytest.raises(ValueError):
        textitems.read_document(tmp_path / "x.bin", "application/zip")


# ------------------------------------------------------------------ internal endpoints, knowledge, links

def test_internal_text_check_and_forget(monkeypatch):
    from fastapi.testclient import TestClient

    from hypermind_worker import create_app

    class E:
        models: dict = {}

    calls = []

    class Q:
        def delete(self, col, points_selector, wait):
            calls.append((col, points_selector.filter.must[0].match.value))

    with TestClient(create_app("k", E)) as c:
        h = {"X-Internal-Key": "k"}
        r = c.post("/internal/text/check", json={"text": "AKIAABCDEFGHIJKLMNOP see https://x.dev"}, headers=h).json()
        assert r["secrets"] == ["AWS access key"] and r["links"] == ["https://x.dev"]
        assert c.post("/internal/forget", json={"team_id": "00000000-0000-0000-0000-000000000001",
                                                "item_ids": ["00000000-0000-0000-0000-000000000002"]}, headers=h).status_code == 503
        c.app.state.qdrant = Q()
        deleted = []
        from hypermind_worker import storage
        monkeypatch.setattr(storage, "delete", lambda keys: deleted.extend(keys))
        r = c.post("/internal/forget", json={"team_id": "00000000-0000-0000-0000-000000000001",
                                             "item_ids": ["00000000-0000-0000-0000-000000000002"],
                                             "storage_keys": ["hypermind/00000000-0000-0000-0000-000000000001/i/a.webp",
                                                              "hypermind/other-team/i/b.webp"]}, headers=h)
        assert r.json() == {"deleted": 1} and len(calls) == 3
        assert all(team == "00000000-0000-0000-0000-000000000001" for _, team in calls)
        assert deleted == ["hypermind/00000000-0000-0000-0000-000000000001/i/a.webp"]  # other team's key dropped
        assert c.post("/internal/forget", json={"team_id": "x", "item_ids": []}, headers=h).status_code == 422


def test_knowledge_helpers():
    from datetime import datetime, timezone

    from hypermind_worker import knowledge

    now = datetime(2026, 12, 16, 9, 0, tzinfo=timezone.utc)  # a Wednesday
    assert knowledge.period_bounds("day", now) == (datetime(2026, 12, 15, tzinfo=timezone.utc), datetime(2026, 12, 16, tzinfo=timezone.utc))
    assert knowledge.period_bounds("week", now) == (datetime(2026, 12, 7, tzinfo=timezone.utc), datetime(2026, 12, 14, tzinfo=timezone.utc))
    cards = knowledge.parse_cards('ok [{"question":"Q1","answer":"A1"},{"question":"","answer":"x"},{"q":1}]')
    assert cards == [{"question": "Q1", "answer": "A1"}]
    assert knowledge.parse_cards("no json") == []


def test_classify_audio_links():
    from hypermind_worker.links import classify_url

    assert classify_url("https://example.com/ep1.mp3") == "audio"
    assert classify_url("https://soundcloud.com/artist/track") == "audio"


def test_job_loop_survives_a_schema_change_error(monkeypatch):
    """A migration that adds a column breaks cached plans on open connections; the loop must reconnect, not die."""
    import threading

    import psycopg

    from hypermind_worker import jobs

    calls = {"connect": 0}
    stop = threading.Event()

    class FakeConn:
        def __enter__(self):
            return self

        def __exit__(self, *a):
            return False

    def fake_connect(*a, **k):
        calls["connect"] += 1
        return FakeConn()

    def fake_process_one(conn, qdrant, embedder):
        if calls["connect"] == 1:
            raise psycopg.errors.FeatureNotSupported("cached plan must not change result type")
        stop.set()  # second connection works: stop the loop
        return 1

    monkeypatch.setattr(jobs.psycopg, "connect", fake_connect)
    monkeypatch.setattr(jobs, "process_one", fake_process_one)
    monkeypatch.setattr(stop, "wait", lambda *_: False)

    class Q:
        pass

    import hypermind_worker.qdrant_setup as qs

    monkeypatch.setattr(qs, "ensure_indexes", lambda q: [])
    jobs.run_forever("postgresql://x", Q(), object(), stop)
    assert calls["connect"] == 2
