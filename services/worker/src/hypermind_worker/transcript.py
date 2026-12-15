"""Speech to text with one output format for every provider (docs/16 section 5).

Providers:
- ``elevenlabs``: ElevenLabs Scribe with ``diarize=true`` (speaker_id per word, audio events,
  language_code; API reference read 2026-12-13).
- ``local``: Demucs (voice / music separation) -> WhisperX (word alignment) -> pyannote
  (speakers). Heavy (PyTorch); imported lazily, so the worker runs without it installed.
- ``whisper``: faster-whisper (already a dependency); segment timings, no speakers.

``auto`` = ElevenLabs when its key is set, else local when installed, else whisper. Any provider
failure falls back down that chain and adds a user-safe note.
"""

from __future__ import annotations

import logging
import os
import re
from dataclasses import dataclass, field
from pathlib import Path

import httpx

log = logging.getLogger("hypermind.transcript")

ELEVENLABS_STT_URL = "https://api.elevenlabs.io/v1/speech-to-text"
PROVIDERS = ("auto", "elevenlabs", "local", "whisper")


@dataclass
class Word:
    start_ms: int
    end_ms: int
    text: str
    speaker: str | None = None


@dataclass
class Event:
    start_ms: int
    end_ms: int
    label: str  # e.g. "music", "laughter"


@dataclass
class Transcript:
    words: list[Word] = field(default_factory=list)
    events: list[Event] = field(default_factory=list)
    language: str | None = None
    provider: str | None = None
    has_music: bool | None = None

    @property
    def speakers(self) -> list[str]:
        seen: list[str] = []
        for w in self.words:
            if w.speaker and w.speaker not in seen:
                seen.append(w.speaker)
        return seen

    def text_between(self, start_ms: int, end_ms: int) -> str:
        return _join([w for w in self.words if w.start_ms < end_ms and w.end_ms > start_ms])

    def to_json(self) -> dict:
        return {"language": self.language, "provider": self.provider, "has_music": self.has_music,
                "words": [w.__dict__ for w in self.words], "events": [e.__dict__ for e in self.events]}


def _join(words: list[Word]) -> str:
    out = ""
    for w in words:
        t = w.text.strip()
        if not t:
            continue
        out += t if (not out or re.match(r"^[.,!?;:%)\]]", t)) else " " + t
    return out


def speaker_label(raw: str | None, order: dict[str, str]) -> str | None:
    """speaker_0 / SPEAKER_01 -> "Speaker 1", "Speaker 2" in order of first appearance."""
    if not raw:
        return None
    if raw not in order:
        order[raw] = f"Speaker {len(order) + 1}"
    return order[raw]


# ------------------------------------------------------------------ ElevenLabs

def parse_elevenlabs(body: dict) -> Transcript:
    order: dict[str, str] = {}
    t = Transcript(language=body.get("language_code"), provider="elevenlabs")
    for w in body.get("words") or []:
        if w.get("start") is None:
            continue
        s, e = int(float(w["start"]) * 1000), int(float(w.get("end", w["start"])) * 1000)
        kind = w.get("type")
        if kind == "word":
            t.words.append(Word(s, e, w.get("text") or "", speaker_label(w.get("speaker_id"), order)))
        elif kind == "audio_event":
            label = (w.get("text") or "").strip("()[] ").lower()
            if label:
                t.events.append(Event(s, e, label))
    t.has_music = any("music" in ev.label for ev in t.events)
    return t


def transcribe_elevenlabs(path: Path, client: httpx.Client | None = None) -> Transcript:
    key = os.environ["ELEVENLABS_API_KEY"]
    own = client is None
    client = client or httpx.Client(timeout=300)
    try:
        with path.open("rb") as fh:
            r = client.post(ELEVENLABS_STT_URL, headers={"xi-api-key": key},
                            data={"model_id": os.environ.get("ELEVENLABS_STT_MODEL", "scribe_v2"),
                                  "tag_audio_events": "true", "timestamps_granularity": "word", "diarize": "true"},
                            files={"file": (path.name, fh, "application/octet-stream")})
    finally:
        if own:
            client.close()
    if r.status_code != 200:
        raise RuntimeError(f"ElevenLabs speech-to-text answered {r.status_code}")  # body may echo input
    return parse_elevenlabs(r.json())


# ------------------------------------------------------------------ local: Demucs + WhisperX + pyannote

def local_available() -> bool:
    import importlib.util

    return importlib.util.find_spec("whisperx") is not None


def separate_voice(path: Path, workdir: Path) -> tuple[Path, bool | None]:
    """Demucs two-stem split. Returns (vocals file, has_music). Without Demucs: (input, None)."""
    try:
        import demucs.separate  # noqa: F401  (lazy, optional)
    except ImportError:
        return path, None
    import demucs.separate

    out = workdir / "demucs"
    demucs.separate.main(["--two-stems", "vocals", "-n", os.environ.get("DEMUCS_MODEL", "htdemucs"),
                          "-o", str(out), str(path)])
    vocals = next(out.rglob("vocals.wav"), None)
    music = next(out.rglob("no_vocals.wav"), None)
    has_music = _rms(music) > 0.02 if music else None
    return (vocals or path), has_music


def _rms(path: Path) -> float:
    import av
    import numpy as np

    total, n = 0.0, 0
    with av.open(str(path)) as c:
        for frame in c.decode(audio=0):
            a = frame.to_ndarray().astype("float32")
            total += float((a ** 2).sum())
            n += a.size
    return (total / n) ** 0.5 if n else 0.0


def transcribe_local(path: Path, workdir: Path) -> Transcript:
    import whisperx  # lazy: heavy optional dependency

    device = os.environ.get("LOCAL_AUDIO_DEVICE", "cpu")
    voice, has_music = separate_voice(path, workdir)
    model = whisperx.load_model(os.environ.get("WHISPERX_MODEL", "small"), device,
                                compute_type="int8" if device == "cpu" else "float16",
                                download_root=os.environ.get("WHISPER_CACHE"))
    audio = whisperx.load_audio(str(voice))
    result = model.transcribe(audio)
    language = result.get("language")
    align, meta = whisperx.load_align_model(language_code=language, device=device)
    result = whisperx.align(result["segments"], align, meta, audio, device)
    token = os.environ.get("HF_TOKEN")
    if token:
        try:
            from whisperx.diarize import DiarizationPipeline

            diar = DiarizationPipeline(use_auth_token=token, device=device)(audio)
            result = whisperx.assign_word_speakers(diar, result)
        except Exception:  # missing licence click, no model: words keep no speaker
            log.warning("pyannote diarization unavailable; splitting speakers at pauses", exc_info=True)
    order: dict[str, str] = {}
    t = Transcript(language=language, provider="local", has_music=has_music)
    for seg in result.get("segments", []):
        for w in seg.get("words", []):
            if w.get("start") is None:
                continue
            t.words.append(Word(int(w["start"] * 1000), int(w.get("end", w["start"]) * 1000), w.get("word", ""),
                                speaker_label(w.get("speaker") or seg.get("speaker"), order)))
    if not order:
        log.info("no speaker labels (pyannote not set up); timeline splits turns at pauses")
    if has_music:
        end = t.words[-1].end_ms if t.words else 0
        t.events.append(Event(0, end, "music"))
    return t


# ------------------------------------------------------------------ faster-whisper (light local)

def transcribe_whisper(path: Path) -> Transcript:
    from hypermind_worker import media  # existing faster-whisper loader

    cues = media.transcribe_whisper(path)
    t = Transcript(provider="whisper")
    for c in cues:  # segment timings spread evenly over the words
        words = c.text.split()
        step = (c.end_ms - c.start_ms) / max(1, len(words))
        for i, w in enumerate(words):
            t.words.append(Word(int(c.start_ms + i * step), int(c.start_ms + (i + 1) * step), w))
    return t


def from_cues(cues: list, provider: str) -> Transcript:
    """Published captions (subtitles) as a transcript: no speakers, cue timings spread over words."""
    t = Transcript(provider=provider)
    for c in cues:
        words = c.text.split()
        step = (c.end_ms - c.start_ms) / max(1, len(words))
        for i, w in enumerate(words):
            t.words.append(Word(int(c.start_ms + i * step), int(c.start_ms + (i + 1) * step), w))
    return t


# ------------------------------------------------------------------ choice + fallback

def chain(provider: str) -> list[str]:
    has_el = bool(os.environ.get("ELEVENLABS_API_KEY"))
    order = {"elevenlabs": ["elevenlabs", "local", "whisper"], "local": ["local", "whisper", "elevenlabs"],
             "whisper": ["whisper"], "auto": ["elevenlabs", "local", "whisper"]}.get(provider, ["elevenlabs", "local", "whisper"])
    return [p for p in order if (p != "elevenlabs" or has_el) and (p != "local" or local_available())]


def transcribe(path: Path, workdir: Path, provider: str = "auto", notes: list[str] | None = None) -> Transcript:
    notes = notes if notes is not None else []
    last: Exception | None = None
    for p in chain(provider):
        try:
            if p == "elevenlabs":
                t = transcribe_elevenlabs(path)
            elif p == "local":
                t = transcribe_local(path, workdir)
            else:
                t = transcribe_whisper(path)
            if provider not in ("auto", p):
                notes.append(f"Transcribed with {p} because {provider} was not available")
            log.info("transcribed %s with %s: %d words, %d speakers", path.name, p, len(t.words), len(t.speakers))
            return t
        except Exception as e:  # noqa: BLE001 - fall back to the next provider
            last = e
            log.warning("%s transcription failed: %s", p, e)
    raise RuntimeError("no transcription provider worked") from last
