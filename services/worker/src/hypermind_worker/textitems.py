"""Text as knowledge (docs/16 section 7): notes, pasted / shared text, skill files, code, documents.

Pure functions plus document readers (.txt/.md/.pdf/.docx, D34). Secrets in text are found by
pattern before saving (D37: the API blocks saving; the worker also refuses to index them).
"""

from __future__ import annotations

import re
from pathlib import Path

from hypermind_worker.extract import Part, split_paragraphs, split_sections

# Common credential formats. Conservative: high-signal prefixes and private key blocks only.
SECRET_PATTERNS: list[tuple[str, re.Pattern]] = [
    ("AWS access key", re.compile(r"\b(?:AKIA|ASIA)[0-9A-Z]{16}\b")),
    ("GitHub token", re.compile(r"\b(?:ghp|gho|ghu|ghs|ghr)_[A-Za-z0-9]{36,}\b|\bgithub_pat_[A-Za-z0-9_]{40,}\b")),
    ("OpenAI key", re.compile(r"\bsk-(?:proj-|svcacct-)?[A-Za-z0-9_-]{32,}\b")),
    ("Anthropic key", re.compile(r"\bsk-ant-[A-Za-z0-9_-]{32,}\b")),
    ("Google API key", re.compile(r"\bAIza[0-9A-Za-z_-]{35}\b")),
    ("Slack token", re.compile(r"\bxox[abposr]-[A-Za-z0-9-]{10,}\b")),
    ("Stripe key", re.compile(r"\b(?:sk|rk)_live_[A-Za-z0-9]{20,}\b")),
    ("private key", re.compile(r"-----BEGIN (?:RSA |EC |OPENSSH |DSA |PGP )?PRIVATE KEY-----")),
    ("connection string with password", re.compile(r"\b(?:postgres(?:ql)?|mysql|mongodb(?:\+srv)?|redis)://[^\s:/@]+:[^\s@]{3,}@")),
    ("JWT", re.compile(r"\beyJ[A-Za-z0-9_-]{10,}\.eyJ[A-Za-z0-9_-]{10,}\.[A-Za-z0-9_-]{10,}\b")),
    ("HyperMind token", re.compile(r"\b(?:hm|hs)_[A-Za-z0-9_-]{24,}\b")),
]

URL_RE = re.compile(r"https?://[^\s<>()\"'`]+[^\s<>()\"'`.,;:!?]")
CODE_HINTS = re.compile(r"(^|\n)\s*(import |from \S+ import|def |class |function |const |let |fn |pub |#include|package |SELECT |<\w+[ >])")


def find_secrets(text: str) -> list[str]:
    """Names of credential types found (never the values)."""
    return [name for name, rx in SECRET_PATTERNS if rx.search(text or "")]


def redact_secrets(text: str) -> str:
    for name, rx in SECRET_PATTERNS:
        text = rx.sub(f"[{name} removed]", text)
    return text


def extract_links(text: str, limit: int = 50) -> list[str]:
    return list(dict.fromkeys(URL_RE.findall(text or "")))[:limit]


def detect_kind(text: str, hint: str | None = None, language: str | None = None) -> str:
    """note | skill | snippet | document | log."""
    if hint in ("skill", "note", "snippet", "document"):
        return hint
    t = text.strip()
    if language or t.startswith("```") or (len(CODE_HINTS.findall(t)) >= 2 and t.count("\n") >= 2):
        return "snippet"
    headings = len(re.findall(r"(?m)^#{1,3} \S", t))
    if headings >= 2 and re.search(r"(?im)^\s*([-*] |\d+\. )?(always|never|must|do not|don't|use |when )", t):
        return "skill"
    if len(re.findall(r"(?m)^\s*(\d{4}-\d{2}-\d{2}[ T]\d{2}:\d{2}|\[?(ERROR|WARN|INFO|DEBUG)\]?\b|Traceback|at \S+\(\S+:\d+\))", t)) >= 3:
        return "log"
    if headings >= 2 or len(t) > 4000:
        return "document"
    return "note"


def title_for(text: str, limit: int = 80) -> str | None:
    for ln in text.splitlines():
        s = ln.strip().lstrip("#").strip().strip("`")
        if s:
            return s if len(s) <= limit else (s[:limit].rsplit(" ", 1)[0] or s[:limit]) + "…"
    return None


def split_text(text: str, kind: str, language: str | None = None) -> list[Part]:
    """Structure-aware passages: headings keep their path; code stays whole (or by top-level block);
    short notes stay one passage."""
    t = text.strip()
    if not t:
        return []
    if kind == "snippet":
        body = re.sub(r"^```[\w+-]*\n|\n?```$", "", t)
        head = f"code ({language})" if language else "code"
        if len(body) <= 4000:
            return [Part("body", body, head)]
        blocks = re.split(r"\n(?=(?:def |class |function |export |fn |pub |func |public |private ))", body)
        return [Part("body", b.strip(), head) for blk in blocks for b in split_paragraphs(blk, limit=4000) if b.strip()]
    if kind in ("skill", "document") or re.search(r"(?m)^#{1,6} \S", t):
        chunk_kind = "skill_section" if kind == "skill" else "doc_section"
        parts = [Part(chunk_kind, piece, heading or None) for heading, body in split_sections(t) for piece in split_paragraphs(body)]
        return parts or [Part(chunk_kind, t)]
    if len(t) <= 1600:
        return [Part("body", t)]
    return [Part("body", p) for p in split_paragraphs(t)]


# ------------------------------------------------------------------ documents

TEXT_TYPES = {"text/plain", "text/markdown", "text/x-markdown"}
PDF_TYPES = {"application/pdf"}
DOCX_TYPES = {"application/vnd.openxmlformats-officedocument.wordprocessingml.document"}


def read_document(path: Path, content_type: str) -> tuple[str, list[Part]]:
    """Returns (full text, passages). PDFs split by page; DOCX by heading styles."""
    if content_type in TEXT_TYPES or path.suffix.lower() in (".txt", ".md", ".markdown"):
        text = path.read_text("utf-8", errors="replace")
        return text, split_text(text, "document" if re.search(r"(?m)^#{1,6} ", text) else detect_kind(text))
    if content_type in PDF_TYPES or path.suffix.lower() == ".pdf":
        from pypdf import PdfReader

        reader = PdfReader(str(path))
        parts, texts = [], []
        for i, page in enumerate(reader.pages, 1):
            txt = (page.extract_text() or "").strip()
            texts.append(txt)
            parts += [Part("doc_section", p, f"Page {i}") for p in split_paragraphs(txt) if p.strip()]
        return "\n\n".join(texts), parts
    if content_type in DOCX_TYPES or path.suffix.lower() == ".docx":
        import docx

        d = docx.Document(str(path))
        md = []
        for p in d.paragraphs:
            style = (p.style.name or "").lower() if p.style is not None else ""
            level = int(style.split()[-1]) if style.startswith("heading") and style.split()[-1].isdigit() else 0
            md.append(("#" * min(level, 6) + " " if level else "") + p.text)
        text = "\n".join(md)
        return text, split_text(text, "document")
    raise ValueError("unsupported document type")
