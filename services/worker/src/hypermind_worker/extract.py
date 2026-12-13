"""Extraction and chunking for web pages: article, docs, page (docs/05-ingestion.md 3-5)."""

from __future__ import annotations

import json
import re
from dataclasses import dataclass, field

import trafilatura

ARTICLE_LD_TYPES = {"Article", "NewsArticle", "BlogPosting", "TechArticle"}
CHUNK_CHARS = 1600  # ~400 tokens (05 section 5)


@dataclass
class Part:
    kind: str  # chunk_kind enum value
    content: str
    heading: str | None = None
    start_ms: int | None = None  # transcript and frame timestamps
    end_ms: int | None = None
    speaker: str | None = None  # timeline segments ("Speaker 1")


@dataclass
class Extracted:
    item_type: str
    title: str | None
    author: str | None
    published_at: str | None  # ISO date string from trafilatura, or None
    parts: list[Part] = field(default_factory=list)
    extraction_status: str = "full"  # full | partial | failed
    error: str | None = None
    duration_ms: int | None = None
    frames: list = field(default_factory=list)  # media.Frame, for image vectors
    workdir: object = None  # temp folder of downloaded media; deleted after storing
    source_meta: dict = field(default_factory=dict)  # items.source_meta (migration 0008)
    card: dict | None = None  # AI summary card (items.card)
    summary: str | None = None  # items.summary
    raw: dict | None = None  # raw transcript / scenes / details, stored as JSON in object storage
    cover: object = None  # Path of the real cover image, if downloaded
    keep_file: object = None  # (Path, content_type) of the original to keep in storage
    original_key: str | None = None  # already in storage (uploads)


def _ld_types(html: str) -> set[str]:
    types: set[str] = set()
    for m in re.finditer(r'<script[^>]+application/ld\+json[^>]*>(.*?)</script>', html, re.S | re.I):
        try:
            data = json.loads(m.group(1))
        except ValueError:
            continue
        for obj in data if isinstance(data, list) else [data]:
            if isinstance(obj, dict):
                t = obj.get("@type")
                types.update(t if isinstance(t, list) else [t] if isinstance(t, str) else [])
    return types


def _og_type(html: str) -> str | None:
    m = re.search(r'<meta[^>]+property=["\']og:type["\'][^>]+content=["\']([^"\']+)', html, re.I)
    return m.group(1).lower() if m else None


def classify_html(html: str, main_text: str) -> str:
    """Stage 2, step 3-4: og:type / JSON-LD, else >= 300 words of main text means article."""
    if (_og_type(html) or "").startswith("video") or "VideoObject" in _ld_types(html):
        return "video"
    if _og_type(html) == "article" or _ld_types(html) & ARTICLE_LD_TYPES:
        return "article"
    return "article" if len(main_text.split()) >= 300 else "page"


def split_paragraphs(text: str, limit: int = CHUNK_CHARS) -> list[str]:
    """Paragraph-boundary chunks of about `limit` chars with 1-paragraph overlap (05 section 5).
    A single paragraph longer than `limit` is cut on sentence ends."""
    paras: list[str] = []
    for p in (p.strip() for p in re.split(r"\n\s*\n", text)):
        if not p:
            continue
        while len(p) > limit:
            cut = p.rfind(". ", 0, limit)
            cut = cut + 1 if cut > limit // 2 else limit
            paras.append(p[:cut].strip())
            p = p[cut:].strip()
        if p:
            paras.append(p)
    chunks, cur = [], []
    for p in paras:
        if cur and sum(len(x) + 2 for x in cur) + len(p) > limit:
            chunks.append("\n\n".join(cur))
            cur = [cur[-1]] if len(cur[-1]) + len(p) + 2 <= limit else []
        cur.append(p)
    if cur:
        chunks.append("\n\n".join(cur))
    return chunks


def split_sections(markdown: str) -> list[tuple[str | None, str]]:
    """Docs: one section per h1-h3 with the heading path; code blocks stay inside sections."""
    sections: list[tuple[str | None, str]] = []
    path: list[str] = []
    buf: list[str] = []
    in_code = False

    def flush() -> None:
        body = "\n".join(buf).strip()
        if body:
            sections.append((" > ".join(path) or None, body))
        buf.clear()

    for line in markdown.splitlines():
        if line.strip().startswith("```"):
            in_code = not in_code
        m = None if in_code else re.match(r"^(#{1,3})\s+(.*\S)\s*$", line)
        if m:
            flush()
            level = len(m.group(1))
            path[:] = path[: level - 1] + [m.group(2).strip("# ")]
        else:
            buf.append(line)
    flush()
    return sections


CODE_MARK = "HMCODEBLOCK{}X"
_CODE_MARK_RE = re.compile(r"`*HMCODEBLOCK(\d+)X`*")


def _code_text(pre) -> str:
    """Text of a <pre>. Highlighters often put each line in its own element without newline
    characters, so join those elements line by line; otherwise keep the text as it is."""
    lines = pre.xpath(".//*[@data-line or contains(concat(' ', normalize-space(@class), ' '), ' line ')]")
    if len(lines) > 1 and "\n" not in pre.text_content().strip():
        return "\n".join(ln.text_content().rstrip() for ln in lines).strip("\n")
    return pre.text_content().strip("\n")


def _code_widget(pre, code: str):
    """The outermost element around a <pre> that holds little besides the code (tabs, copy
    buttons, file names). Docs sites wrap code in such widgets and trafilatura drops them as
    boilerplate, so the marker has to replace the whole widget."""
    node = pre
    while True:
        parent = node.getparent()
        if parent is None or parent.tag in ("body", "article", "main", "section"):
            return node
        if len(parent.text_content()) - len(code) > 120:  # real prose around it: stop here
            return node
        node = parent


def protect_code_blocks(html: str) -> tuple[str, list[str]]:
    """Swap every code widget (<pre> and its wrappers) for a marker paragraph before trafilatura,
    which drops some code blocks and glues the lines of others (seen on nextjs.org and
    tailwindcss.com, 2026-12-03). Returns the new HTML and the code blocks;
    `restore_code_blocks` puts them back."""
    from lxml import etree
    from lxml import html as lxml_html

    try:
        doc = lxml_html.fromstring(html)
    except (ValueError, TypeError, etree.ParserError):  # empty or not parseable: leave it to trafilatura
        return html, []
    blocks: list[str] = []
    for pre in doc.xpath("//pre"):
        if doc not in pre.iterancestors():  # inside a widget already replaced (other tabs)
            continue
        code = _code_text(pre)
        if not code.strip():
            continue
        widget = _code_widget(pre, code)
        parent = widget.getparent()
        if parent is None:
            continue
        marker = lxml_html.Element("p")
        marker.text = CODE_MARK.format(len(blocks))
        marker.tail = widget.tail
        blocks.append(code)
        parent.replace(widget, marker)
    return (lxml_html.tostring(doc, encoding="unicode") if blocks else html), blocks


def restore_code_blocks(text: str, blocks: list[str], fenced: bool) -> str:
    def put(m: re.Match) -> str:
        i = int(m.group(1))
        if i >= len(blocks):
            return ""
        return f"\n```\n{blocks[i]}\n```\n" if fenced else f"\n{blocks[i]}\n"

    return _CODE_MARK_RE.sub(put, text) if blocks else text


def extract_web(html: str, url: str, type_hint: str | None) -> Extracted:
    meta = trafilatura.extract_metadata(html, default_url=url)
    title = (meta.title if meta else None) or None
    author = (meta.author if meta else None) or None
    date = (meta.date if meta else None) or None
    html, code_blocks = protect_code_blocks(html)
    text = trafilatura.extract(html, url=url, include_comments=False, include_tables=True) or ""
    text = restore_code_blocks(text, code_blocks, fenced=False)
    item_type = type_hint or classify_html(html, text)
    if item_type not in ("article", "docs", "page"):
        item_type = "page"

    parts: list[Part] = []
    if item_type == "docs":
        md = trafilatura.extract(html, url=url, include_comments=False, include_tables=True,
                                 output_format="markdown", include_formatting=True)
        md = restore_code_blocks(md, code_blocks, fenced=True) if md else text
        for heading, body in split_sections(md):
            for piece in split_paragraphs(body):
                parts.append(Part("doc_section", piece, heading))
    else:
        parts = [Part("body", c) for c in split_paragraphs(text)]

    words = len(text.split())
    if words == 0:
        status, error = "partial", "Could not read the main text of this page"
    else:
        status, error = ("full", None) if words >= 150 else ("partial", None)
    return Extracted(item_type, title, author, date, parts, status, error)


def metadata_part(title: str | None, domain: str | None, author: str | None,
                  tags: list[str], note: str | None, shared_text: str | None) -> Part:
    """Always added so an item is findable even when extraction is partial (05 section 5)."""
    fields = [title, domain, author, " ".join(tags) if tags else None, note, shared_text]
    return Part("metadata", "\n".join(f for f in fields if f))


def map_document(title: str | None, note: str | None, parts: list[Part]) -> str:
    """Item-level text for the map and 'similar items' (docs/architecture/10-visualizer.md 1)."""
    body = " ".join(p.content for p in parts if p.kind != "metadata")[:1000]
    return "\n".join(x for x in (title, note, body) if x) or (parts[-1].content if parts else "")
