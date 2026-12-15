"""Knowledge pipeline (docs/16-reel-understanding-plan.md): reels / videos, audio, text, uploads.

Every extractor returns ``Extracted`` with timeline ``segment`` parts, optional ``summary`` part and
card, ``source_meta`` and the raw data. Optional steps (video model, summary, cover) never fail an
item; they add a note. Storage of files happens in ``jobs.store``.
"""

from __future__ import annotations

import logging
import re
import tempfile
from dataclasses import dataclass
from datetime import datetime, timezone
from pathlib import Path

import psycopg

from hypermind_worker import frames as keyframes
from hypermind_worker import llm, media, meta, segments, storage, textitems, transcript, video, visual
from hypermind_worker.extract import Extracted, Part, split_paragraphs

log = logging.getLogger("hypermind.pipeline")

AUDIO_TYPES = ("audio/",)
VIDEO_TYPES = ("video/",)
IMAGE_TYPES = ("image/",)
SUMMARY_MIN_CHARS = 600  # short notes do not need a summary card


@dataclass
class TeamConfig:
    llm_provider: str | None = None
    llm_model: str | None = None
    audio_provider: str = "auto"
    video_provider: str = "auto"
    summaries: bool = True
    keep_video: bool = False
    frame_descriptions: bool = False
    schema: int = 6  # 7 = team_settings exists, 8 = migration 0008 applied

    @property
    def llm(self) -> bool:
        return bool(self.llm_provider and self.llm_model)


_schema_cache: int | None = None


def schema_level(conn: psycopg.Connection) -> int:
    """Which migrations exist, so the worker runs before and after 0007/0008 are applied."""
    global _schema_cache
    if _schema_cache is None:
        rows = {r["k"] for r in conn.execute(
            "SELECT table_name || '.' || column_name AS k FROM information_schema.columns "
            "WHERE table_schema = 'public' AND ((table_name = 'items' AND column_name = 'source_meta') "
            "OR (table_name = 'images' AND column_name = 'visual_tags') "
            "OR (table_name = 'team_settings' AND column_name IN ('team_id', 'audio_provider')))").fetchall()}
        base = 8 if {"items.source_meta", "team_settings.audio_provider"} <= rows else 7 if "team_settings.team_id" in rows else 6
        _schema_cache = 10 if base == 8 and "images.visual_tags" in rows else base  # 10 = migration 0010 (visual tags)
    return _schema_cache


def team_config(conn: psycopg.Connection, team_id: str) -> TeamConfig:
    level = schema_level(conn)
    cfg = TeamConfig(schema=level)
    if level < 7:
        return cfg
    cols = "llm_provider, llm_model, frame_descriptions" + (", audio_provider, video_provider, summaries, keep_video" if level >= 8 else "")
    row = conn.execute(f"SELECT {cols} FROM team_settings WHERE team_id = %s", (team_id,)).fetchone()
    if row:
        for k, v in row.items():
            if v is not None:
                setattr(cfg, k, v)
    return cfg


def _caption_parts(caption: str | None) -> list[Part]:
    return [Part("caption", c) for c in split_paragraphs(caption.strip())] if caption and caption.strip() else []


def _card(cfg: TeamConfig, kind: str, title: str | None, material: str, notes: list[str]) -> dict | None:
    if not (cfg.llm and cfg.summaries) or len(material) < SUMMARY_MIN_CHARS // 3:
        return None
    try:
        return segments.summary_card(cfg.llm_provider, cfg.llm_model, kind, title, material)
    except llm.LlmError as e:
        notes.append(f"Summary skipped: {e}")
    except Exception:  # noqa: BLE001
        log.exception("summary card failed")
        notes.append("Summary skipped after an error")
    return None


def _finish(ex: Extracted, cfg: TeamConfig, kind: str, material: str, notes: list[str]) -> Extracted:
    card = _card(cfg, kind, ex.title, material, notes)
    if card:
        ex.card, ex.summary = card, card.get("summary")
        ex.parts.append(Part("summary", segments.card_text(card)))
        if card.get("title") and (not ex.title or ex.title.lower().startswith(("video by", "post by", "media"))):
            ex.title = card["title"][:200]
    ex.error = "; ".join(dict.fromkeys(notes)) or ex.error
    return ex


def _ocr(frames: list) -> None:
    for f in frames:
        try:
            f.ocr_text = media.ocr(f.path)
        except Exception:  # noqa: BLE001 - OCR is best effort per frame
            log.warning("OCR failed for %s", f.path.name, exc_info=True)
            f.ocr_text = ""
        if sum(ch.isalpha() for ch in f.ocr_text) < 3 and not visual.has_timer_text(f.ocr_text):
            f.ocr_text = ""  # noise like "000000"; but a clock like 00:10:23 is a countdown people remember
    visual.annotate(frames)


def _title(info_title: str | None, caption: str | None) -> str | None:
    t = info_title
    if (not t or t.lower().startswith(("video by ", "post by "))) and caption:
        t = textitems.title_for(caption) or t
    return t


# ------------------------------------------------------------------ reels and videos

def process_video_file(path: Path, workdir: Path, item_type: str, cfg: TeamConfig, caption: str | None,
                       duration_ms: int | None, caption_cues: list, notes: list[str]):
    """Frames, transcript, video understanding and segments for one local video file."""
    if not duration_ms:
        duration_ms = _duration_ms(path)
    kf = keyframes.extract(path, workdir)
    _ocr(kf)
    tr = None
    if caption_cues:
        tr = transcript.from_cues(caption_cues, "subtitles")
    elif media.has_audio(path):
        try:
            tr = transcript.transcribe(path, workdir, cfg.audio_provider, notes)
        except Exception:  # noqa: BLE001 - keep frames and caption
            log.exception("transcription failed")
            notes.append("The sound could not be transcribed; saved caption and on-screen text")
    else:
        notes.append("This video has no sound; saved its caption and on-screen text")
    vu = video.understand(path, kf, cfg.video_provider, cfg.llm_provider, cfg.llm_model, caption, duration_ms, notes)
    if vu:
        video.cross_check(vu.scenes, kf)
    segs = segments.video_segments(duration_ms or 0, [f.frame_ms for f in kf if f.scene_start], tr, kf,
                                   vu.scenes if vu else None)
    return kf, tr, vu, segs, duration_ms


def _duration_ms(path: Path) -> int | None:
    import av

    try:
        with av.open(str(path)) as c:
            return int(c.duration / 1000) if c.duration else None
    except Exception:  # noqa: BLE001
        return None


def _segment_parts(segs: list[segments.Segment]) -> list[Part]:
    return [Part("segment", s.content(), None, s.start_ms, s.end_ms, s.speaker) for s in segs]


def extract_reel(url: str, item_type: str, cfg: TeamConfig) -> Extracted:
    notes: list[str] = []
    try:
        d = media.download(url, item_type)
    except media.MediaError as e:
        if e.retryable:
            from hypermind_worker.links import FetchError

            raise FetchError(e.user_message, retryable=True) from e
        return Extracted(item_type, None, None, None, [], "partial", e.user_message)
    info, notes = d.info, list(d.notes)
    caption = info.get("description")
    smeta = meta.source_meta(info, datetime.now(timezone.utc).isoformat())
    ex = Extracted(item_type if d.has_video else "social_post", _title(info.get("title"), caption),
                   info.get("uploader") or info.get("channel"), meta.published_at(info), _caption_parts(caption),
                   duration_ms=int(info["duration"] * 1000) if info.get("duration") else None, workdir=d.workdir,
                   source_meta=smeta)
    ex.cover = media.download_cover(smeta.get("cover_url"), d.workdir)
    kf, tr, vu, segs = [], None, None, []
    if d.file:
        kf, tr, vu, segs, ex.duration_ms = process_video_file(d.file, d.workdir, item_type, cfg, caption,
                                                              ex.duration_ms, d.caption_cues, notes)
        if cfg.keep_video:
            ex.keep_file = (d.file, "video/mp4")
    elif d.caption_cues:
        tr = transcript.from_cues(d.caption_cues, "subtitles")
        segs = segments.video_segments(ex.duration_ms or (d.caption_cues[-1].end_ms if d.caption_cues else 0), [], tr, [])
    ex.parts += _segment_parts(segs)
    ex.frames = kf
    if tr:
        smeta.update({k: v for k, v in {"language": smeta.get("language") or tr.language, "has_music": tr.has_music,
                                         "speakers": tr.speakers or None, "transcript_provider": tr.provider}.items() if v is not None})
    if vu:
        smeta["video_provider"] = vu.provider
    if item_type == "reel" and not (tr and tr.words):
        notes.append("No speech found; using caption, on-screen text and the picture")
    ex.raw = {"info": _raw_info(info), "transcript": tr.to_json() if tr else None,
              "scenes": [s.__dict__ for s in vu.scenes] if vu else None, "video_summary": vu.summary if vu else None,
              "frames": [{"ms": f.frame_ms, "scene_start": f.scene_start, "ocr": f.ocr_text} for f in kf]}
    has_content = any(p.kind == "segment" for p in ex.parts)
    ex.extraction_status = "full" if has_content and caption else ("partial" if ex.parts or ex.title else "failed")
    material = "\n".join([caption or "", vu.summary if vu and vu.summary else ""] +
                         [f"[{segments.clock(s.start_ms)}] {s.content()}" for s in segs])
    return _finish(ex, cfg, item_type, material, notes)


RAW_KEYS = ("id", "title", "description", "uploader", "uploader_id", "channel", "timestamp", "upload_date", "duration",
            "view_count", "like_count", "comment_count", "track", "artist", "location", "tags", "language",
            "webpage_url", "thumbnail", "extractor_key")


def _raw_info(info: dict) -> dict:
    return {k: info.get(k) for k in RAW_KEYS if info.get(k) is not None}


# ------------------------------------------------------------------ audio

def process_audio_file(path: Path, workdir: Path, cfg: TeamConfig, title: str | None, smeta: dict, notes: list[str]) -> Extracted:
    try:
        tr = transcript.transcribe(path, workdir, cfg.audio_provider, notes)
    except Exception:  # noqa: BLE001
        log.exception("audio transcription failed")
        return Extracted("audio", title, None, None, [], "failed", "The recording could not be transcribed",
                         source_meta=smeta, workdir=workdir)
    segs = segments.audio_segments(tr)
    smeta.update({k: v for k, v in {"language": tr.language, "has_music": tr.has_music, "speakers": tr.speakers or None,
                                     "transcript_provider": tr.provider}.items() if v is not None})
    words = " ".join(w.text for w in tr.words[:40])
    ex = Extracted("audio", title or textitems.title_for(words) or "Recording", None, None, _segment_parts(segs),
                   "full" if segs else "partial", duration_ms=_duration_ms(path) or (tr.words[-1].end_ms if tr.words else None),
                   workdir=workdir, source_meta=smeta, raw={"transcript": tr.to_json()})
    if not segs:
        notes.append("No speech found in this recording")
    material = "\n".join(f"[{segments.clock(s.start_ms)}] {s.speaker or ''}: {s.said}" for s in segs)
    return _finish(ex, cfg, "audio recording", material, notes)


def extract_audio_url(url: str, cfg: TeamConfig) -> Extracted:
    try:
        d = media.download(url, "audio")
    except media.MediaError as e:
        if e.retryable:
            from hypermind_worker.links import FetchError

            raise FetchError(e.user_message, retryable=True) from e
        return Extracted("audio", None, None, None, [], "partial", e.user_message)
    info = d.info
    smeta = meta.source_meta(info, datetime.now(timezone.utc).isoformat())
    if not d.file:
        return Extracted("audio", info.get("title"), info.get("uploader"), meta.published_at(info),
                         _caption_parts(info.get("description")), "partial", "; ".join(d.notes) or None,
                         workdir=d.workdir, source_meta=smeta)
    ex = process_audio_file(d.file, d.workdir, cfg, info.get("title"), smeta, list(d.notes))
    ex.author, ex.published_at = info.get("uploader") or info.get("channel"), meta.published_at(info)
    ex.parts = _caption_parts(info.get("description")) + ex.parts
    ex.cover = media.download_cover(smeta.get("cover_url"), d.workdir)
    ex.raw = {**(ex.raw or {}), "info": _raw_info(info)}
    return ex


# ------------------------------------------------------------------ text

def extract_text(text: str, type_hint: str | None, cfg: TeamConfig, language: str | None = None) -> Extracted:
    notes: list[str] = []
    secrets = textitems.find_secrets(text)
    if secrets:  # the API blocks these (D37); never index one that slipped through
        text = textitems.redact_secrets(text)
        notes.append("Removed " + ", ".join(sorted(set(secrets))) + " before indexing")
    kind = textitems.detect_kind(text, type_hint, language)
    item_type = {"note": "note", "snippet": "snippet", "skill": "skill", "document": "document", "log": "note"}[kind]
    if cfg.schema < 8 and item_type in ("note", "snippet"):
        item_type = "page"  # enum values arrive with migration 0008
    title = textitems.title_for(text)
    parts = textitems.split_text(text, kind, language)
    links = textitems.extract_links(text)
    smeta = {k: v for k, v in {"text_kind": kind, "links": links or None, "language": language}.items() if v}
    ex = Extracted(item_type, title, None, None, parts, "full" if parts else "failed", source_meta=smeta)
    return _finish(ex, cfg, f"text {kind}", text if len(text) >= SUMMARY_MIN_CHARS else "", notes)


# ------------------------------------------------------------------ uploads

def extract_upload(upload: dict, cfg: TeamConfig, note: str | None) -> Extracted:
    """A file the user uploaded (row from ``uploads``, already filtered by team)."""
    ct = (upload["content_type"] or "").lower()
    workdir = Path(tempfile.mkdtemp(prefix="hm-upload-"))
    safe = re.sub(r"[^A-Za-z0-9._-]", "_", upload["filename"])[-80:] or "file"
    path = workdir / safe
    storage.download(upload["storage_key"], path)
    notes: list[str] = []
    name_title = Path(upload["filename"]).stem.replace("_", " ").strip() or None
    if ct.startswith(AUDIO_TYPES):
        ex = process_audio_file(path, workdir, cfg, note and textitems.title_for(note) or name_title,
                                {"filename": upload["filename"]}, notes)
    elif ct.startswith(VIDEO_TYPES):
        kf, tr, vu, segs, dur = process_video_file(path, workdir, "video", cfg, note, None, [], notes)
        ex = Extracted("video", name_title, None, None, _segment_parts(segs), "full" if segs else "partial",
                       duration_ms=dur, frames=kf, workdir=workdir, source_meta={"filename": upload["filename"]},
                       raw={"transcript": tr.to_json() if tr else None, "scenes": [s.__dict__ for s in vu.scenes] if vu else None})
        ex = _finish(ex, cfg, "video", "\n".join(s.content() for s in segs), notes)
    elif ct.startswith(IMAGE_TYPES):
        ex = extract_image(path, workdir, cfg, name_title, notes)
    else:
        try:
            text, parts = textitems.read_document(path, ct)
        except ValueError as e:
            from hypermind_worker.jobs import UnsupportedType

            raise UnsupportedType("This file type is not processed") from e
        secrets = textitems.find_secrets(text)
        if secrets:
            parts = [Part(p.kind, textitems.redact_secrets(p.content), p.heading) for p in parts]
            notes.append("Removed " + ", ".join(sorted(set(secrets))) + " before indexing")
        ex = Extracted("document", textitems.title_for(text) or name_title, None, None, parts,
                       "full" if parts else "failed", workdir=workdir, source_meta={"filename": upload["filename"]})
        ex = _finish(ex, cfg, "document", text, notes)
    ex.original_key = upload["storage_key"]
    ex.workdir = workdir
    return ex


def extract_image(path: Path, workdir: Path, cfg: TeamConfig, title: str | None, notes: list[str]) -> Extracted:
    """Screenshot / photo / UI reference: OCR, image vector, optional AI description."""
    from PIL import Image

    img = Image.open(path).convert("RGB")
    img.thumbnail((1600, 1600))
    p = workdir / "image.webp"
    img.save(p, "WEBP", quality=82)
    f = keyframes.KeyFrame(0, p, img.width, img.height, True)
    _ocr([f])
    if cfg.llm:
        try:
            f.description = llm.describe_frame(cfg.llm_provider, cfg.llm_model, p, None)
        except llm.LlmError as e:
            notes.append(f"Image description skipped: {e}")
    parts = [Part("ocr", f.ocr_text)] if f.ocr_text else []
    if f.visual_caption and not f.description and cfg.schema >= 7:
        parts.append(Part("visual", f.visual_caption))  # what the picture looks like, searchable as text
    if f.description:
        parts.append(Part("visual", f.description) if cfg.schema >= 7 else Part("body", f.description))
    ex = Extracted("ui_reference", title or textitems.title_for(f.ocr_text), None, None, parts,
                   "full" if parts else "partial", frames=[f], workdir=workdir)
    ex.error = "; ".join(notes) or None
    return ex
