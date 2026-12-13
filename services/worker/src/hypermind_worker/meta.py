"""Reel / video details from yt-dlp's info dict (docs/16 section 2). Pure functions, no network.

Which fields Instagram actually returns is open item V30; every field is optional.
"""

from __future__ import annotations

import re
from datetime import datetime, timezone

HASHTAG = re.compile(r"(?<![\w&])#([\w\u0080-\uffff]{1,100})")
MENTION = re.compile(r"(?<![\w.])@([A-Za-z0-9._]{1,30})")


def hashtags(text: str | None) -> list[str]:
    return list(dict.fromkeys(h.lower() for h in HASHTAG.findall(text or "")))


def mentions(text: str | None) -> list[str]:
    return list(dict.fromkeys(m.rstrip(".").lower() for m in MENTION.findall(text or "")))


def _int(v) -> int | None:
    try:
        return int(v) if v is not None else None
    except (TypeError, ValueError):
        return None


def published_at(info: dict) -> str | None:
    """Exact upload time when available (timestamp), else the upload day."""
    ts = info.get("timestamp") or info.get("release_timestamp")
    if ts:
        return datetime.fromtimestamp(int(ts), tz=timezone.utc).isoformat()
    d = info.get("upload_date")
    if d and len(d) == 8:
        return f"{d[:4]}-{d[4:6]}-{d[6:]}T00:00:00+00:00"
    return None


def source_meta(info: dict, read_at: str) -> dict:
    caption = info.get("description") or ""
    handle = info.get("uploader_id") or info.get("channel_id") or None
    if handle and not str(handle).isdigit():
        handle = str(handle).lstrip("@").lower()
    else:
        handle = (info.get("channel") or info.get("uploader") or "") or None
    music = {k: v for k, v in {"track": info.get("track"), "artist": info.get("artist") or info.get("creator")}.items() if v}
    stats = {k: v for k, v in {"views": _int(info.get("view_count")), "likes": _int(info.get("like_count")),
                               "comments": _int(info.get("comment_count"))}.items() if v is not None}
    meta = {
        "creator": info.get("uploader") or info.get("channel"),
        "creator_handle": handle,
        "hashtags": hashtags(caption) or [t.lower() for t in info.get("tags") or [] if isinstance(t, str)][:30],
        "mentions": mentions(caption),
        "music": music or None,
        "location": info.get("location"),
        "language": info.get("language"),
        "stats": {**stats, "read_at": read_at} if stats else None,
        "cover_url": info.get("thumbnail"),
        "webpage_url": info.get("webpage_url"),
    }
    return {k: v for k, v in meta.items() if v not in (None, [], {}, "")}
