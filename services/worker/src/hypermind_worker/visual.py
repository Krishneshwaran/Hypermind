"""Model-free visual features of one image or video frame (docs/18-saas-plan.md section 5).

People remember pictures loosely: "a black screen with a countdown", "a red slide with big white text". Those
memories are mostly about brightness, colour and a few kinds of text, which can be read from the pixels and the
OCR text without any AI model. The result is a small fixed vocabulary of tags plus a short phrase, stored per
frame and searched together with the embeddings, so recall works even where no vision model is configured.

The tag vocabulary is a contract with the API (`services/api/src/recall.rs`); change both together.
"""

from __future__ import annotations

import re
from dataclasses import dataclass, field
from pathlib import Path

import numpy as np

TAGS = (
    "dark_screen", "light_screen", "colorful", "high_contrast", "title_card", "timer", "numbers_only",
    "text_heavy", "code_like", "colour_red", "colour_orange", "colour_yellow", "colour_green", "colour_blue",
    "colour_purple", "colour_pink",
)

# 10:23:05, 00:10, 1.02.33, "00 : 10 : 23". A lone "12.99" is a price, so a dot only counts with three groups.
# The lookarounds stop it matching inside longer numbers (a phone number).
_CLOCK = re.compile(r"(?<![\d:.])(?:\d{1,2}\s*:\s*\d{2}(?:\s*[:.]\s*\d{2})?|\d{1,2}\.\d{2}\.\d{2})(?![\d:.]\d)")
_UNITS = re.compile(r"\b\d{1,3}\s*(?:days?|d|hours?|hrs?|h|minutes?|mins?|m|seconds?|secs?|s)\b", re.I)
_WORDS = re.compile(r"countdown|count\s*down|launching\s+in|starts?\s+in|coming\s+soon|time\s+left|ends?\s+in", re.I)
_CODE = re.compile(r"[{};]|=>|\bdef\b|\bfunction\b|\bimport\b|\bconst\b|\bclass\b|\breturn\b|</?\w+>")

# Hue ranges in degrees on the colour wheel (a pixel is "coloured" only if saturated and not too dark).
_HUES = (("red", 345, 15), ("orange", 15, 40), ("yellow", 40, 70), ("green", 70, 165), ("blue", 165, 255),
         ("purple", 255, 300), ("pink", 300, 345))

PHRASES = {
    "dark_screen": "dark screen with black background",
    "light_screen": "bright white screen with light background",
    "colorful": "colourful",
    "high_contrast": "high contrast",
    "title_card": "title card with few words",
    "timer": "countdown timer with clock numbers",
    "numbers_only": "large numbers",
    "text_heavy": "lots of text like a slide or article",
    "code_like": "code on screen",
}


@dataclass
class Visual:
    tags: list[str] = field(default_factory=list)
    caption: str = ""
    mean_luma: float = 0.0


def has_timer_text(ocr: str) -> bool:
    """Clock-like numbers (10:23:05), unit counts (02 days 10 hrs) or countdown wording."""
    if not ocr:
        return False
    return bool(_CLOCK.search(ocr) or len(_UNITS.findall(ocr)) >= 2 or _WORDS.search(ocr))


def _dominant_colour(hsv: np.ndarray) -> tuple[str | None, float]:
    h, s, v = hsv[..., 0].astype(np.float32) * (360 / 255), hsv[..., 1] / 255.0, hsv[..., 2] / 255.0
    coloured = (s > 0.4) & (v > 0.3)
    frac = float(coloured.mean())
    if frac < 0.25:
        return None, frac
    best, best_share = None, 0.0
    hc = h[coloured]
    for name, lo, hi in _HUES:
        m = ((hc >= lo) | (hc < hi)) if lo > hi else ((hc >= lo) & (hc < hi))
        share = float(m.mean())
        if share > best_share:
            best, best_share = name, share
    return (best if best_share >= 0.5 else None), frac


def analyze(path: str | Path, ocr_text: str = "") -> Visual:
    """Tags and a caption from the pixels of `path` and the OCR text found in it."""
    from PIL import Image

    with Image.open(path) as im:
        im = im.convert("RGB")
        im.thumbnail((160, 160))
        rgb = np.asarray(im, dtype=np.float32)
        hsv = np.asarray(im.convert("HSV"))
    luma = rgb @ np.array([0.2126, 0.7152, 0.0722], dtype=np.float32)
    dark, bright = float((luma < 45).mean()), float((luma > 210).mean())
    tags: list[str] = []
    if dark >= 0.7:
        tags.append("dark_screen")
    elif bright >= 0.7:
        tags.append("light_screen")
    colour, coloured_frac = _dominant_colour(hsv)
    if colour:
        tags.append(f"colour_{colour}")
    if coloured_frac > 0.6 and not colour:
        tags.append("colorful")
    if float(luma.std()) > 75:
        tags.append("high_contrast")

    text = (ocr_text or "").strip()
    letters = sum(c.isalpha() for c in text)
    digits = sum(c.isdigit() for c in text)
    words = len(text.split())
    if has_timer_text(text):
        tags.append("timer")
    if digits >= 3 and letters < 3:
        tags.append("numbers_only")
    if len(text) >= 150:
        tags.append("text_heavy")
    if len(_CODE.findall(text)) >= 3:
        tags.append("code_like")
    if 0 < words <= 6 and ("dark_screen" in tags or "light_screen" in tags or colour):
        tags.append("title_card")

    parts = [PHRASES[t] for t in tags if t in PHRASES]
    if colour:
        parts.insert(0, f"{colour} background")
    if "timer" in tags:
        clock = _CLOCK.search(text)
        if clock:
            shown = re.sub(r"\s+", "", clock.group(0))
            parts.append("timer showing " + shown)
    return Visual(tags=tags, caption=", ".join(parts), mean_luma=float(luma.mean()))


def annotate(frames: list) -> None:
    """Sets `visual_tags` and `visual_caption` on each frame (objects with `path` and `ocr_text`). Never raises:
    a frame that cannot be read simply gets no tags."""
    for f in frames:
        try:
            v = analyze(f.path, getattr(f, "ocr_text", ""))
            f.visual_tags, f.visual_caption = v.tags, v.caption or None
        except Exception:  # noqa: BLE001 - best effort per frame, like OCR
            f.visual_tags, f.visual_caption = [], None
