"""Object storage for frames and thumbnails: Cloudflare R2 through its S3 API (open item V4).

Keys: `hypermind/<team_id>/<item_id>/<uuid>.jpg` (12-security.md section 3: not guessable). The
bucket may be shared with other projects, so everything stays under the `hypermind/` prefix.
Storage is optional: without STORAGE_* variables frames keep only OCR text and vectors.
"""

from __future__ import annotations

import logging
import os
import uuid
from pathlib import Path

log = logging.getLogger("hypermind.storage")
PREFIX = "hypermind"

_client = None


def enabled() -> bool:
    return all(os.environ.get(k) for k in ("STORAGE_ENDPOINT", "STORAGE_BUCKET", "STORAGE_ACCESS_KEY_ID", "STORAGE_SECRET_ACCESS_KEY"))


def _s3():
    global _client
    if _client is None:
        import boto3
        from botocore.config import Config

        _client = boto3.client(
            "s3",
            endpoint_url=os.environ["STORAGE_ENDPOINT"],
            aws_access_key_id=os.environ["STORAGE_ACCESS_KEY_ID"],
            aws_secret_access_key=os.environ["STORAGE_SECRET_ACCESS_KEY"],
            region_name="auto",  # R2 uses "auto" (Cloudflare R2 S3 API docs)
            config=Config(signature_version="s3v4", retries={"max_attempts": 3}),
        )
    return _client


def new_key(team_id: str, item_id: str, ext: str = "jpg") -> str:
    return f"{PREFIX}/{team_id}/{item_id}/{uuid.uuid4()}.{ext}"


def upload(key: str, path: Path, content_type: str = "image/jpeg") -> None:
    _s3().upload_file(str(path), os.environ["STORAGE_BUCKET"], key, ExtraArgs={"ContentType": content_type})


def upload_bytes(key: str, data: bytes, content_type: str = "application/json") -> None:
    _s3().put_object(Bucket=os.environ["STORAGE_BUCKET"], Key=key, Body=data, ContentType=content_type)


def download(key: str, path: Path) -> None:
    """Uploaded files (`hypermind/<team>/uploads/...`) are fetched to a temp file for processing."""
    if not key.startswith(PREFIX + "/"):
        raise ValueError("refusing a key outside the hypermind/ prefix")
    _s3().download_file(os.environ["STORAGE_BUCKET"], key, str(path))


def delete(keys: list[str]) -> None:
    """Best effort: a failed delete only leaves an orphan file, never breaks processing."""
    keys = [k for k in keys if k and k.startswith(PREFIX + "/")]
    if not keys or not enabled():
        return
    try:
        _s3().delete_objects(Bucket=os.environ["STORAGE_BUCKET"], Delete={"Objects": [{"Key": k} for k in keys], "Quiet": True})
    except Exception:  # noqa: BLE001
        log.warning("could not delete %d old objects", len(keys), exc_info=True)
