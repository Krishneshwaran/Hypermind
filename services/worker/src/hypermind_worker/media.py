"""Reels and videos (docs/05-ingestion.md sections 4.4, 4.5).

Download with yt-dlp, read subtitles or transcribe with faster-whisper, sample frames with PyAV
(which bundles its own FFmpeg libraries, so no system ffmpeg is needed), OCR the frames with
RapidOCR. Everything runs on CPU.
"""

from __future__ import annotations

import logging
import os
import re
import shutil
import tempfile
from dataclasses import dataclass, field
from pathlib import Path

import httpx

log = logging.getLogger("hypermind.media")

MAX_DOWNLOAD_BYTES = 200 * 1024 * 1024  # 05 section 7
MAX_REEL_SECONDS = 10 * 60
MAX_TRANSCRIBE_SECONDS = 20 * 60
REEL_WINDOW_S, VIDEO_WINDOW_S, OVERLAP_S = 30, 60, 5  # 05 section 5
# Whisper's own defaults for "this segment is not speech" (no_speech_threshold, log_prob_threshold).
NO_SPEECH_PROB, MIN_AVG_LOGPROB = 0.6, -1.0


class MediaError(Exception):
    """Download or read failed. `user_message` is shown in the app; `retryable` drives retries."""

    def __init__(self, user_message: str, retryable: bool = False):
        super().__init__(user_message)
        self.user_message = user_message
        self.retryable = retryable


@dataclass
class Cue:
    start_ms: int
    end_ms: int
    text: str


@dataclass
class Frame:
    frame_ms: int
    path: Path
    width: int
    height: int
    ocr_text: str = ""
    description: str | None = None  # vision-model description, when the team enabled it


@dataclass
class Media:
    title: str | None
    uploader: str | None
    description: str | None
    duration_s: float | None
    upload_date: str | None  # YYYYMMDD from yt-dlp
    cues: list[Cue] = field(default_factory=list)
    transcript_source: str | None = None  # "subtitles" | "whisper" | "elevenlabs" | None
    has_video: bool = True  # False for photo-only posts
    frames: list[Frame] = field(default_factory=list)
    notes: list[str] = field(default_factory=list)  # user-safe remarks for partial results


class _YdlLog:
    """Routes yt-dlp messages to our logger; the user sees only MediaError.user_message."""

    def debug(self, msg: str) -> None:
        log.debug(msg)

    def info(self, msg: str) -> None:
        log.debug(msg)

    def warning(self, msg: str) -> None:
        log.info("yt-dlp: %s", msg[:300])

    def error(self, msg: str) -> None:
        log.info("yt-dlp: %s", msg[:300])


def _ydl_opts(workdir: Path) -> dict:
    opts: dict = {
        "quiet": True,
        "no_warnings": True,
        "logger": _YdlLog(),
        "noplaylist": True,
        "socket_timeout": 20,
        "outtmpl": str(workdir / "media.%(ext)s"),
        # One file with audio and video, so nothing has to be merged (no ffmpeg needed).
        "format": "best[ext=mp4][height<=720]/best[height<=720]/best",
        "max_filesize": MAX_DOWNLOAD_BYTES,
        # yt-dlp needs a JavaScript runtime for full YouTube support (yt-dlp README, 2026.11.23).
        "js_runtimes": {os.environ.get("YTDLP_JS_RUNTIME", "node"): {}},
    }
    cookies = os.environ.get("INSTAGRAM_COOKIES_FILE")
    if cookies and Path(cookies).is_file():
        opts["cookiefile"] = cookies
    return opts


def _login_needed(msg: str) -> bool:
    return any(s in msg.lower() for s in ("login", "cookies", "empty media response", "not granting access", "private"))


def platform_downloads_enabled() -> bool:
    """May the worker download video from social platforms on a person's behalf? Their terms of service generally forbid
    automated downloading (docs/18 section 6, D49), so a production server leaves it OFF unless PLATFORM_DOWNLOADS=1;
    development defaults to on. Without it a link is saved with its public details only, and the person can upload the file."""
    v = os.environ.get("PLATFORM_DOWNLOADS")
    if v is not None:
        return v.strip().lower() not in ("", "0", "false", "no")
    return os.environ.get("HYPERMIND_ENV", "").strip().lower() != "production"


def _extract(url: str, opts: dict, download: bool) -> dict:
    import yt_dlp

    if download and not platform_downloads_enabled():
        raise MediaError("Downloading video from this site is turned off on this server. Saved the link and its details; upload the video file to save it in full")

    try:
        with yt_dlp.YoutubeDL(opts) as y:
            return y.extract_info(url, download=download)
    except yt_dlp.utils.DownloadError as e:
        msg = str(e)
        if "instagram" in url and _login_needed(msg):
            raise MediaError("Instagram needs a login to read this reel — saved the link and caption only") from e
        if _login_needed(msg):
            raise MediaError("This video needs a login to read — saved the link only") from e
        if "429" in msg or "timed out" in msg.lower():
            raise MediaError("The video site is rate limiting us; will retry", retryable=True) from e
        if "File is larger than max-filesize" in msg:
            raise MediaError("Video is larger than 200 MB — saved the link only") from e
        raise MediaError("Video could not be read") from e


def parse_vtt(text: str) -> list[Cue]:
    """WebVTT to cues. Auto-captions repeat each line while it scrolls; repeats are dropped."""
    cues: list[Cue] = []
    ts = re.compile(r"(?:(\d+):)?(\d{2}):(\d{2})\.(\d{3})\s+-->\s+(?:(\d+):)?(\d{2}):(\d{2})\.(\d{3})")

    def ms(h, m, s, f):
        return ((int(h or 0) * 60 + int(m)) * 60 + int(s)) * 1000 + int(f)

    seen_last = ""
    for block in re.split(r"\n\s*\n", text.replace("\r", "")):
        lines = block.strip().split("\n")
        idx = next((i for i, ln in enumerate(lines) if ts.search(ln)), None)
        if idx is None:
            continue
        m = ts.search(lines[idx])
        body = " ".join(re.sub(r"<[^>]+>", "", ln).strip() for ln in lines[idx + 1 :]).strip()
        for line in [p for p in re.split(r"(?<=\S)\s{2,}", body) if p]:
            if line and line != seen_last:
                cues.append(Cue(ms(*m.group(1, 2, 3, 4)), ms(*m.group(5, 6, 7, 8)), line))
                seen_last = line
    return cues


def windows(cues: list[Cue], window_s: int, overlap_s: int = OVERLAP_S) -> list[Cue]:
    """Group cues into windows of window_s seconds; each window starts overlap_s before the
    previous one ends (05 section 5). Empty windows (pauses) are skipped."""
    if not cues:
        return []
    step = (window_s - overlap_s) * 1000
    out: list[Cue] = []
    start, last = cues[0].start_ms, cues[-1].end_ms
    while start < last:
        stop = start + window_s * 1000
        group = [c for c in cues if c.start_ms < stop and c.end_ms > start]
        text = " ".join(c.text for c in group)
        if group and (not out or text != out[-1].text):
            out.append(Cue(group[0].start_ms, group[-1].end_ms, text))
        start += step
    return out

_whisper = None


def _whisper_model():
    global _whisper
    if _whisper is None:
        from faster_whisper import WhisperModel

        size = os.environ.get("WHISPER_MODEL", "small")  # D8: measured on the setup PC, see ADR 0008
        _whisper = WhisperModel(size, device="cpu", compute_type="int8", download_root=os.environ.get("WHISPER_CACHE"))
    return _whisper


ELEVENLABS_STT_URL = "https://api.elevenlabs.io/v1/speech-to-text"
SENTENCE_END = (".", "?", "!", "।", "。")
CUE_MAX_MS = 12_000  # one cue at most ~12 s, like Whisper segments
CUE_GAP_MS = 800  # a pause this long starts a new cue


def words_to_cues(words: list[dict]) -> list[Cue]:
    """ElevenLabs word list -> cues split at sentence ends, pauses or every ~12 s.
    Audio events such as (music) are skipped: they are not speech (05 section 4.4)."""
    cues: list[Cue] = []
    buf: list[str] = []
    start = end = None
    for w in words:
        kind, text = w.get("type"), w.get("text") or ""
        if kind == "spacing":
            if buf:
                buf.append(" ")
            continue
        if kind != "word" or w.get("start") is None:
            continue
        ws, we = int(float(w["start"]) * 1000), int(float(w.get("end", w["start"])) * 1000)
        if buf and end is not None and (ws - end > CUE_GAP_MS or ws - start > CUE_MAX_MS):
            cues.append(Cue(start, end, "".join(buf).strip()))
            buf, start = [], None
        if start is None:
            start = ws
        buf.append(text)
        end = we
        if text.endswith(SENTENCE_END):
            cues.append(Cue(start, end, "".join(buf).strip()))
            buf, start = [], None
    if buf and start is not None and "".join(buf).strip():
        cues.append(Cue(start, end, "".join(buf).strip()))
    return cues


def transcribe_elevenlabs(path: Path, client: httpx.Client | None = None) -> list[Cue]:
    """ElevenLabs Scribe (docs: elevenlabs.io/docs/api-reference/speech-to-text/convert)."""
    key = os.environ["ELEVENLABS_API_KEY"]
    own = client is None
    client = client or httpx.Client(timeout=300)
    try:
        with path.open("rb") as fh:
            r = client.post(ELEVENLABS_STT_URL, headers={"xi-api-key": key},
                            data={"model_id": os.environ.get("ELEVENLABS_STT_MODEL", "scribe_v2"),
                                  "tag_audio_events": "true", "timestamps_granularity": "word"},
                            files={"file": (path.name, fh, "application/octet-stream")})
    finally:
        if own:
            client.close()
    if r.status_code != 200:
        # Never log the key; the body holds only ElevenLabs' error message.
        raise RuntimeError(f"ElevenLabs speech-to-text answered {r.status_code}: {r.text[:200]}")
    return words_to_cues(r.json().get("words") or [])


def has_audio(path: Path) -> bool:
    """True if the file has at least one sound stream (PyAV)."""
    import av

    try:
        with av.open(str(path)) as container:
            return len(container.streams.audio) > 0
    except Exception:  # unreadable file: let the transcriber report it
        return True


def transcribe(path: Path) -> tuple[list[Cue], str]:
    """Returns the cues and which engine made them. TRANSCRIBE_PROVIDER=elevenlabs uses Scribe and
    falls back to local Whisper if it fails (no credits, outage); the default is Whisper."""
    if os.environ.get("TRANSCRIBE_PROVIDER", "whisper").lower() == "elevenlabs" and os.environ.get("ELEVENLABS_API_KEY"):
        try:
            cues = transcribe_elevenlabs(path)
            log.info("transcribed %s with ElevenLabs (%s): %d cues", path.name, os.environ.get("ELEVENLABS_STT_MODEL", "scribe_v2"), len(cues))
            return cues, "elevenlabs"
        except (httpx.HTTPError, RuntimeError, ValueError) as e:
            log.warning("ElevenLabs transcription failed, using Whisper: %s", e)
    cues = transcribe_whisper(path)
    log.info("transcribed %s with Whisper: %d cues", path.name, len(cues))
    return cues, "whisper"


def transcribe_whisper(path: Path) -> list[Cue]:
    segments, _info = _whisper_model().transcribe(str(path), beam_size=5, vad_filter=True)
    cues = []
    for s in segments:
        if s.no_speech_prob > NO_SPEECH_PROB and s.avg_logprob < MIN_AVG_LOGPROB:
            continue  # music or silence (05 section 4.4)
        text = s.text.strip()
        if text:
            cues.append(Cue(int(s.start * 1000), int(s.end * 1000), text))
    return cues


def sample_frames(path: Path, duration_s: float | None, workdir: Path) -> list[Frame]:
    """Frames at 1 s, 25 %, 50 % and 75 % of the duration (05 section 4.4), decoded with PyAV."""
    import av

    times = [min(1.0, duration_s / 2)] if duration_s else [1.0]  # clips shorter than 1 s too
    if duration_s and duration_s > 4:
        times += [duration_s * f for f in (0.25, 0.5, 0.75)]
    times = sorted({round(t, 1) for t in times if not duration_s or t < duration_s})[:5]
    frames: list[Frame] = []
    with av.open(str(path)) as container:
        stream = container.streams.video[0]
        for t in times:
            container.seek(int(t / stream.time_base), stream=stream, any_frame=False, backward=True)
            for frame in container.decode(stream):
                if frame.time is not None and frame.time + 0.05 >= t:
                    img = frame.to_image()
                    p = workdir / f"frame_{int(t * 1000)}.jpg"
                    img.save(p, quality=85)
                    frames.append(Frame(int(t * 1000), p, img.width, img.height))
                    break
    return frames


_ocr = None


def ocr(path: Path) -> str:
    global _ocr
    if _ocr is None:
        from rapidocr import RapidOCR  # D7: RapidOCR (pip only, ONNX); Tesseract needs a system install

        _ocr = RapidOCR()
    res = _ocr(str(path))
    return " ".join(t.strip() for t in (res.txts or []) if t and t.strip())


def _has_video(info: dict) -> bool:
    """True if yt-dlp found something to download (the post itself or any carousel entry)."""
    if info.get("formats") or info.get("url"):
        return True
    return any(_has_video(e) for e in (info.get("entries") or []) if isinstance(e, dict))


def fetch_media(url: str, item_type: str) -> tuple[Media, Path]:
    """Returns the media and its temp folder. The caller must delete the folder (`cleanup`)."""
    workdir = Path(tempfile.mkdtemp(prefix="hm-media-"))
    try:
        opts = _ydl_opts(workdir)
        # ignore_no_formats_error: photo-only posts still give caption and author (yt-dlp 2026.x).
        info = _extract(url, {**opts, "skip_download": True, "ignore_no_formats_error": True}, download=False)
        duration = info.get("duration")
        media = Media(info.get("title"), info.get("uploader") or info.get("channel"), info.get("description"),
                      duration, info.get("upload_date"))
        is_video = item_type == "video"
        if not _has_video(info):
            media.notes.append("This post has photos only; saved its caption")
            media.has_video = False
            return media, workdir

        if is_video:
            # Subtitles first (05 section 4.5): ask for one language only, to avoid 429s.
            lang = _pick_sub_lang(info)
            if lang:
                _extract(url, {**opts, "skip_download": True, "writesubtitles": True, "writeautomaticsub": True,
                               "subtitleslangs": [lang], "subtitlesformat": "vtt"}, download=True)
                vtt = next(workdir.glob("*.vtt"), None)
                if vtt:
                    media.cues = parse_vtt(vtt.read_text("utf-8", errors="replace"))
                    media.transcript_source = "subtitles"
            if not media.cues and duration and duration > MAX_TRANSCRIBE_SECONDS:
                media.notes.append("Video is longer than 20 minutes and has no subtitles — saved title and description only")
                return media, workdir
        elif duration and duration > MAX_REEL_SECONDS:
            media.notes.append("Reel is longer than 10 minutes — saved title and caption only")
            return media, workdir

        need_file = not media.cues or not is_video  # reels: always frames + Whisper
        if need_file:
            _extract(url, opts, download=True)
            video = next((p for p in workdir.iterdir() if p.name.startswith("media.") and p.suffix != ".vtt"), None)
            if video is None:
                raise MediaError("Video could not be downloaded", retryable=True)
            if not media.cues:
                if not has_audio(video):
                    # Silent clips and some carousel videos have no sound track; ElevenLabs then answers
                    # 400 and Whisper crashes (IndexError in PyAV), which used to fail the whole item.
                    media.notes.append("This video has no sound; saved its caption and on-screen text")
                else:
                    try:
                        media.cues, engine = transcribe(video)
                        media.transcript_source = engine if media.cues else None
                    except Exception:  # a bad sound track must not lose the caption, frames and OCR
                        log.exception("transcribing %s failed", url)
                        media.notes.append("The sound could not be transcribed; saved caption and on-screen text")
            if not is_video:
                media.frames = sample_frames(video, duration, workdir)
                for f in media.frames:
                    f.ocr_text = ocr(f.path)
        return media, workdir
    except Exception:
        cleanup(workdir)
        raise


def _pick_sub_lang(info: dict) -> str | None:
    subs = info.get("subtitles") or {}
    auto = info.get("automatic_captions") or {}
    lang = (info.get("language") or "en").split("-")[0]
    for pool in (subs, auto):
        for key in (lang, f"{lang}-orig", "en", "en-orig"):
            if key in pool:
                return key
    return next(iter(subs), None)


def cleanup(workdir: Path) -> None:
    shutil.rmtree(workdir, ignore_errors=True)


@dataclass
class Download:
    """One download for the knowledge pipeline (docs/16): raw details, the file, published captions."""
    info: dict
    file: Path | None
    caption_cues: list[Cue]
    workdir: Path
    notes: list[str] = field(default_factory=list)
    has_video: bool = True


AUDIO_EXTS = (".mp3", ".m4a", ".wav", ".ogg", ".opus", ".aac", ".flac", ".webm")


def download(url: str, item_type: str) -> Download:
    """Downloads a reel, video or audio link once. Videos use published captions when they exist
    (doc 16 section 5) but are still downloaded (<= 20 min) for frames and video understanding.
    The caller deletes ``workdir`` (``cleanup``)."""
    workdir = Path(tempfile.mkdtemp(prefix="hm-media-"))
    try:
        opts = _ydl_opts(workdir)
        if item_type == "audio":
            opts["format"] = "bestaudio[ext=m4a]/bestaudio/best"
        info = _extract(url, {**opts, "skip_download": True, "ignore_no_formats_error": True}, download=False)
        d = Download(info, None, [], workdir)
        duration = info.get("duration")
        if not _has_video(info):
            d.has_video = False
            d.notes.append("This post has photos only; saved its caption")
            return d
        if item_type == "video":
            lang = _pick_sub_lang(info)
            if lang:
                _extract(url, {**opts, "skip_download": True, "writesubtitles": True, "writeautomaticsub": True,
                               "subtitleslangs": [lang], "subtitlesformat": "vtt"}, download=True)
                vtt = next(workdir.glob("*.vtt"), None)
                if vtt:
                    d.caption_cues = parse_vtt(vtt.read_text("utf-8", errors="replace"))
        limit = MAX_REEL_SECONDS if item_type == "reel" else MAX_TRANSCRIBE_SECONDS * (3 if item_type == "audio" else 1)
        if duration and duration > limit:
            d.notes.append(f"Longer than {limit // 60} minutes; saved details{' and captions' if d.caption_cues else ''} only")
            return d
        _extract(url, opts, download=True)
        d.file = next((p for p in workdir.iterdir() if p.name.startswith("media.") and p.suffix != ".vtt"), None)
        if d.file is None:
            raise MediaError("Media could not be downloaded", retryable=True)
        return d
    except Exception:
        cleanup(workdir)
        raise


def download_cover(cover_url: str | None, workdir: Path) -> Path | None:
    """The reel's real cover image (yt-dlp `thumbnail`), via the SSRF-checked fetcher."""
    if not cover_url:
        return None
    from hypermind_worker.links import FetchError, fetch

    try:
        res = fetch(cover_url)
    except FetchError:
        return None
    if not res.content_type.startswith("image/") or len(res.body) < 500:
        return None
    from io import BytesIO

    from PIL import Image

    try:
        img = Image.open(BytesIO(res.body)).convert("RGB")
    except Exception:  # noqa: BLE001 - unreadable image: no cover
        return None
    img.thumbnail((720, 720))
    p = workdir / "cover.webp"
    img.save(p, "WEBP", quality=80)
    return p
