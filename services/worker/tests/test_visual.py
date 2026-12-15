"""Model-free visual features (visual.py): the "black screen with a countdown" memory."""

from PIL import Image, ImageDraw

from hypermind_worker import visual
from hypermind_worker.frames import KeyFrame


def _img(tmp_path, colour, name="f.png", text=None):
    im = Image.new("RGB", (320, 180), colour)
    if text:
        ImageDraw.Draw(im).text((90, 70), text, fill=(255, 255, 255))
    p = tmp_path / name
    im.save(p)
    return p


def test_black_screen_with_countdown(tmp_path):
    v = visual.analyze(_img(tmp_path, (0, 0, 0), text="00:10:23"), "00:10:23")
    assert "dark_screen" in v.tags and "timer" in v.tags and "numbers_only" in v.tags
    assert "black background" in v.caption and "timer showing 00:10:23" in v.caption


def test_white_and_coloured_screens(tmp_path):
    assert "light_screen" in visual.analyze(_img(tmp_path, (250, 250, 250))).tags
    assert "colour_red" in visual.analyze(_img(tmp_path, (200, 20, 20))).tags
    blue = visual.analyze(_img(tmp_path, (20, 40, 200)))
    assert "colour_blue" in blue.tags and "red background" not in blue.caption


def test_timer_text_variants():
    assert visual.has_timer_text("LAUNCHING IN 02:15:09")
    assert visual.has_timer_text("02 days 10 hrs 33 mins")
    assert visual.has_timer_text("Countdown")
    assert not visual.has_timer_text("call 555 0199 at 9")  # a phone number is not a clock
    assert not visual.has_timer_text("Price: 12.99 dollars")  # a price is not a clock
    assert not visual.has_timer_text("")


def test_text_heavy_and_code(tmp_path):
    code = "function add(a, b) { return a + b; }\nconst x = add(1, 2);\nclass A { run() { return 1; } }\n" * 2
    v = visual.analyze(_img(tmp_path, (30, 30, 30)), code)
    assert "code_like" in v.tags and "text_heavy" in v.tags


def test_annotate_never_raises_and_sets_fields(tmp_path):
    good = KeyFrame(0, _img(tmp_path, (0, 0, 0)), 320, 180, True, ocr_text="00:05")
    bad = KeyFrame(1, tmp_path / "missing.png", 0, 0, False)
    visual.annotate([good, bad])
    assert "timer" in good.visual_tags and "dark_screen" in good.visual_tags
    assert bad.visual_tags == [] and bad.visual_caption is None
