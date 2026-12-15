"""URL normalisation, classification and safe fetching (docs/05-ingestion.md sections 2-3,
docs/architecture/12-security.md section 5)."""

from __future__ import annotations

import hashlib
import ipaddress
import socket
from dataclasses import dataclass
from pathlib import Path
from urllib.parse import parse_qsl, urlencode, urljoin, urlsplit, urlunsplit

import httpx

TRACKING_PARAMS = {"igsh", "igshid", "si", "fbclid", "gclid", "ref", "ref_src", "s", "t", "share_id", "mibextid"}
FETCH_TIMEOUT_S = 15
MAX_HTML_BYTES = 5 * 1024 * 1024
MAX_REDIRECTS = 5
# Contact info is required by some sites (Wikimedia User-Agent policy: "informative User-Agent string with contact information").
USER_AGENT = "HyperMindBot/0.1 (+https://github.com/Dharshaneshwaran/NIRAL_open-innovation; fetches only links a team member shared) httpx/0.29"
DOCS_HOSTS_FILE = Path(__file__).with_name("docs_hosts.txt")


class FetchError(Exception):
    """Fetch failed; `user_message` is safe to show in the app."""

    def __init__(self, user_message: str, retryable: bool = True):
        super().__init__(user_message)
        self.user_message = user_message
        self.retryable = retryable


def normalize_url(url: str) -> str:
    """Doc 05 section 2, steps 3-5 (redirects are followed while fetching)."""
    parts = urlsplit(url.strip())
    scheme = parts.scheme.lower()
    if scheme not in ("http", "https"):
        raise ValueError("only http and https URLs are supported")
    host = (parts.hostname or "").lower()
    if not host:
        raise ValueError("URL has no host")
    if host.startswith("www."):
        host = host[4:]
    netloc = host if parts.port in (None, 80 if scheme == "http" else 443) else f"{host}:{parts.port}"
    query = [(k, v) for k, v in parse_qsl(parts.query, keep_blank_values=True)
             if not k.lower().startswith("utm_") and k.lower() not in TRACKING_PARAMS]
    path = parts.path or "/"
    if path != "/" and path.endswith("/"):
        path = path.rstrip("/") or "/"
    return urlunsplit((scheme, netloc, path, urlencode(query, doseq=True), ""))


def url_hash(normalized: str) -> str:
    return hashlib.sha256(normalized.encode()).hexdigest()


def _docs_hosts() -> list[str]:
    if not DOCS_HOSTS_FILE.exists():
        return []
    return [ln.strip().lower() for ln in DOCS_HOSTS_FILE.read_text("utf-8").splitlines()
            if ln.strip() and not ln.startswith("#")]


def classify_url(normalized: str) -> str | None:
    """Stage 1 (no network). Returns an item_type, or None when the page must be fetched."""
    p = urlsplit(normalized)
    host, path = p.hostname or "", p.path
    segs = [s for s in path.split("/") if s]
    # Also /<account>/reel/<id>, the form Instagram uses on profile pages.
    if host == "instagram.com" and (segs[:1] and segs[0] in ("reel", "reels", "tv") or segs[1:2] == ["reel"]):
        return "reel"
    if host == "instagram.com" and segs[:1] == ["p"]:
        return "social_post"
    if host.endswith("tiktok.com") and "video" in segs:
        return "reel"
    if host in ("youtube.com", "m.youtube.com") and segs[:1] == ["shorts"]:
        return "reel"
    if (host in ("youtube.com", "m.youtube.com") and path == "/watch") or host == "youtu.be":
        return "video"
    if host in ("x.com", "twitter.com") and "status" in segs:
        return "social_post"
    if host in ("threads.net", "threads.com") and "post" in segs:
        return "social_post"
    if host.endswith("reddit.com") and "comments" in segs:
        return "social_post"
    if host.endswith("linkedin.com") and (segs[:1] == ["posts"] or segs[:2] == ["feed", "update"]):
        return "social_post"
    if host == "github.com" and len(segs) == 2:
        return "repo"
    if (host == "dev.to" and len(segs) == 2) or host.endswith("medium.com") or (host.endswith(".substack.com") and segs[:1] == ["p"]):
        return "article"
    if path.lower().endswith(".pdf"):
        return "document"
    # Audio links (docs/16 section 6): direct files and podcast / audio hosts yt-dlp can read.
    if path.lower().endswith((".mp3", ".m4a", ".wav", ".ogg", ".opus", ".aac", ".flac")):
        return "audio"
    if host.endswith("soundcloud.com") and len(segs) >= 2 or host == "podcasts.apple.com" and "id" in path:
        return "audio"
    if "/docs/" in path + "/" or host.startswith(("docs.", "developer.")) or host.endswith(".readthedocs.io"):
        return "docs"
    for entry in _docs_hosts():
        h, _, prefix = entry.partition("/")
        if host == h and path.startswith("/" + prefix):
            return "docs"
    return None


def assert_public_host(host: str) -> None:
    """Block requests to private/internal addresses after DNS resolution (12 section 5)."""
    try:
        infos = socket.getaddrinfo(host, None)
    except socket.gaierror as e:
        raise FetchError("Page could not be reached") from e
    for info in infos:
        ip = ipaddress.ip_address(info[4][0])
        if (ip.is_private or ip.is_loopback or ip.is_link_local or ip.is_reserved
                or ip.is_multicast or ip.is_unspecified):
            raise FetchError("This address is not allowed", retryable=False)


@dataclass
class FetchResult:
    final_url: str
    content_type: str
    body: bytes


def fetch(url: str) -> FetchResult:
    """GET with manual redirects so every hop is checked; size and time limits from 05 section 7.

    Known gap: DNS can change between the check and the connection (rebinding); acceptable at
    hackathon scale, revisit before public use.
    """
    current = url
    with httpx.Client(timeout=FETCH_TIMEOUT_S, follow_redirects=False,
                      headers={"User-Agent": USER_AGENT, "Accept": "text/html,application/xhtml+xml,*/*;q=0.8"}) as client:
        for _ in range(MAX_REDIRECTS + 1):
            parts = urlsplit(current)
            if parts.scheme not in ("http", "https"):
                raise FetchError("Unsupported link", retryable=False)
            assert_public_host(parts.hostname or "")
            try:
                with client.stream("GET", current) as resp:
                    if resp.is_redirect:
                        current = urljoin(current, resp.headers.get("location", ""))
                        continue
                    if resp.status_code >= 400:
                        # 4xx other than 408/429 will not change on retry.
                        retry = resp.status_code >= 500 or resp.status_code in (408, 429)
                        raise FetchError(f"Page returned an error ({resp.status_code})", retryable=retry)
                    data = bytearray()
                    for block in resp.iter_bytes():
                        data += block
                        if len(data) > MAX_HTML_BYTES:
                            raise FetchError("Page is too large", retryable=False)
                    return FetchResult(str(resp.url), resp.headers.get("content-type", "").lower(), bytes(data))
            except httpx.HTTPError as e:
                raise FetchError("Page could not be reached") from e
        raise FetchError("Too many redirects")
