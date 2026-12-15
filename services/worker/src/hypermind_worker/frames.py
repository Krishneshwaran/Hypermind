"""Key frames for reels and videos (docs/16 sections 2-3).

Scene detection (D25): decode at ~4 fps with PyAV, compare small grayscale thumbnails; a mean
difference above SCENE_THRESHOLD starts a new scene. PyAV is already a dependency, so no OpenCV /
PySceneDetect is needed. Every scene start is kept, plus at least one frame every MAX_GAP_S, then
near-duplicates are dropped with a 64-bit difference hash, capped at MAX_FRAMES.
Frames are saved as WebP at <= 720 px (smaller than JPEG at the same quality, V35).
"""

from __future__ import annotations

from dataclasses import dataclass, field
from pathlib import Path

SAMPLE_FPS = 4.0
SCENE_THRESHOLD = 0.18  # mean absolute difference of 32x32 grayscale, 0..1
MAX_GAP_S = 2.0
MAX_FRAMES = 30
DUP_BITS = 6  # dHash Hamming distance at or below this = same picture
MAX_SIDE = 720
WEBP_QUALITY = 78


@dataclass
class KeyFrame:
    frame_ms: int
    path: Path
    width: int
    height: int
    scene_start: bool
    ocr_text: str = ""
    description: str | None = None
    visual_tags: list[str] = field(default_factory=list)  # visual.py, migration 0010
    visual_caption: str | None = None


def _pixels(img) -> list[int]:
    """Flat pixel list (Pillow 12 renamed getdata to get_flattened_data)."""
    get = getattr(img, "get_flattened_data", None) or img.getdata
    return list(get())


def dhash(img) -> int:
    """Difference hash of a PIL image (9x8 grayscale, row gradients)."""
    g = img.convert("L").resize((9, 8))
    px = _pixels(g)
    bits = 0
    for r in range(8):
        for c in range(8):
            bits = (bits << 1) | (px[r * 9 + c] > px[r * 9 + c + 1])
    return bits


def hamming(a: int, b: int) -> int:
    return bin(a ^ b).count("1")


def _small(img) -> list[int]:
    return _pixels(img.convert("L").resize((32, 32)))


def _diff(a: list[int], b: list[int]) -> float:
    return sum(abs(x - y) for x, y in zip(a, b)) / (255 * len(a))


def select(samples: list[tuple[int, object]], max_frames: int = MAX_FRAMES) -> list[tuple[int, object, bool]]:
    """Pure selection logic, testable without video: samples are (ms, PIL image) in time order.
    Returns (ms, image, is_scene_start) for frames to keep."""
    kept: list[tuple[int, object, bool]] = []
    hashes: list[tuple[int, list[int]]] = []
    prev_small = None
    last_kept_ms = -10**9
    for ms, img in samples:
        small = _small(img)
        scene = prev_small is None or _diff(small, prev_small) > SCENE_THRESHOLD
        prev_small = small
        if not scene and ms - last_kept_ms < MAX_GAP_S * 1000:
            continue
        h = dhash(img)
        # dHash ignores overall brightness (two flat frames hash the same), so also compare pixels.
        if any(hamming(h, oh) <= DUP_BITS and _diff(small, os_) < SCENE_THRESHOLD / 2 for oh, os_ in hashes):
            continue
        kept.append((ms, img, scene))
        hashes.append((h, small))
        last_kept_ms = ms
    if len(kept) > max_frames:  # keep scene starts first, then spread the rest evenly
        scenes = [k for k in kept if k[2]][:max_frames]
        rest = [k for k in kept if not k[2]]
        room = max_frames - len(scenes)
        step = max(1, len(rest) // max(1, room)) if room else len(rest) + 1
        kept = sorted(scenes + rest[::step][:room], key=lambda k: k[0])
    return kept


def extract(video: Path, workdir: Path, max_frames: int = MAX_FRAMES) -> list[KeyFrame]:
    import av

    samples: list[tuple[int, object]] = []
    with av.open(str(video)) as c:
        stream = c.streams.video[0]
        stream.thread_type = "AUTO"
        next_t = 0.0
        for frame in c.decode(stream):
            if frame.time is None or frame.time + 1e-6 < next_t:
                continue
            next_t = frame.time + 1 / SAMPLE_FPS
            img = frame.to_image()
            if max(img.size) > MAX_SIDE:
                img.thumbnail((MAX_SIDE, MAX_SIDE))
            samples.append((int(frame.time * 1000), img))
    out: list[KeyFrame] = []
    for ms, img, scene in select(samples, max_frames):
        p = workdir / f"frame_{ms}.webp"
        img.save(p, "WEBP", quality=WEBP_QUALITY, method=4)
        out.append(KeyFrame(ms, p, img.width, img.height, scene))
    return out


def scene_bounds(frames: list[KeyFrame], duration_ms: int) -> list[tuple[int, int]]:
    """Scene time ranges from scene-start frames (at least one scene covering everything)."""
    starts = sorted({f.frame_ms for f in frames if f.scene_start} | {0})
    ends = starts[1:] + [max(duration_ms, starts[-1] + 1)]
    return list(zip(starts, ends))
