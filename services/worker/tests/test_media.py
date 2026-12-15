from hypermind_worker.media import Cue, parse_vtt, windows

VTT = """WEBVTT
Kind: captions
Language: en

00:00:00.000 --> 00:00:02.500 align:start position:0%
All right, so here we are

00:00:02.500 --> 00:00:04.000
All right, so here we are

00:00:04.000 --> 00:00:07.250
<c>in front of the</c> elephants

01:00:00.000 --> 01:00:01.000
an hour later
"""


def test_parse_vtt_drops_repeats_and_tags():
    cues = parse_vtt(VTT)
    assert [c.text for c in cues] == ["All right, so here we are", "in front of the elephants", "an hour later"]
    assert (cues[1].start_ms, cues[1].end_ms) == (4000, 7250)
    assert cues[2].start_ms == 3_600_000


def test_windows_size_overlap_and_gaps():
    cues = [Cue(i * 10_000, i * 10_000 + 9_000, f"s{i}") for i in range(10)]  # 0..99 s
    w = windows(cues, 30, 5)
    assert w[0].text == "s0 s1 s2" and w[0].start_ms == 0
    assert w[1].start_ms <= 25_000  # starts 5 s before the previous window ends
    assert all(b.start_ms >= a.start_ms for a, b in zip(w, w[1:]))
    assert windows([Cue(0, 1000, "a"), Cue(600_000, 601_000, "b")], 30, 5)[-1].text == "b"  # long pause skipped
    assert windows([], 30) == []

def test_platform_downloads_default_off_in_production(monkeypatch):
    from hypermind_worker import media

    monkeypatch.delenv("PLATFORM_DOWNLOADS", raising=False)
    monkeypatch.delenv("HYPERMIND_ENV", raising=False)
    assert media.platform_downloads_enabled() is True  # development
    monkeypatch.setenv("HYPERMIND_ENV", "production")
    assert media.platform_downloads_enabled() is False
    monkeypatch.setenv("PLATFORM_DOWNLOADS", "1")
    assert media.platform_downloads_enabled() is True  # an explicit decision wins
    monkeypatch.setenv("PLATFORM_DOWNLOADS", "0")
    monkeypatch.delenv("HYPERMIND_ENV")
    assert media.platform_downloads_enabled() is False


def test_extract_refuses_downloads_when_off(monkeypatch):
    import pytest

    from hypermind_worker import media

    monkeypatch.setenv("PLATFORM_DOWNLOADS", "0")
    with pytest.raises(media.MediaError) as e:
        media._extract("https://www.instagram.com/reel/x/", {}, download=True)
    assert "upload the video file" in str(e.value)
