"""Embedding models (docs/architecture/adr/0008-embedding-models.md).

Only the worker computes vectors, for stored content and for search queries (ADR 0003),
so ingestion and search always use the same models and the same normalisation.
"""

from __future__ import annotations

import hashlib
import os
import re
import sys
from typing import Literal, Protocol

import numpy as np

TEXT_MODEL = "ibm-granite/granite-embedding-small-english-r2"
IMAGE_MODEL = "google/siglip2-base-patch16-224"
DIMS = {"text": 384, "image_text": 768}

Kind = Literal["text", "image_text"]


class Embedder(Protocol):
    models: dict[str, str]

    def embed_queries(self, texts: list[str], kinds: list[Kind]) -> dict[str, list[list[float]]]: ...

    def embed_documents(self, texts: list[str]) -> list[list[float]]: ...

    def embed_images(self, paths: list[str]) -> list[list[float]]: ...


def l2_normalize(vectors: np.ndarray) -> np.ndarray:
    """Scale each row to length 1. granite-small-r2 output is not normalised (model card)."""
    vectors = np.asarray(vectors, dtype=np.float32)
    norms = np.linalg.norm(vectors, axis=1, keepdims=True)
    if np.any(norms == 0):
        raise ValueError("model returned a zero vector")
    return vectors / norms


class FastEmbedEmbedder:
    """Loads both models once. Model files are cached by fastembed (FASTEMBED_CACHE_PATH)."""

    models = {"text": TEXT_MODEL, "image_text": IMAGE_MODEL}

    def __init__(self) -> None:
        # Windows: fastembed reads the SigLIP 2 tokenizer JSON with the locale encoding (cp1252) and
        # fails with UnicodeDecodeError (seen 2026-12-03). UTF-8 mode is fixed at interpreter start, so
        # it must come from the environment: PYTHONUTF8=1 (in .env) or `python -X utf8`.
        if sys.platform == "win32" and not sys.flags.utf8_mode:
            raise RuntimeError("Set PYTHONUTF8=1 before starting the worker on Windows (see services/worker/README.md)")
        from fastembed import TextEmbedding

        self._text = TextEmbedding(TEXT_MODEL)
        # SigLIP 2 text tower: embeds query text into the same space as the image vectors.
        self._image_text = TextEmbedding(IMAGE_MODEL)
        self._image = None

    def embed_queries(self, texts: list[str], kinds: list[Kind]) -> dict[str, list[list[float]]]:
        out: dict[str, list[list[float]]] = {}
        if "text" in kinds:
            out["text"] = l2_normalize(np.stack(list(self._text.query_embed(texts)))).tolist()
        if "image_text" in kinds:
            out["image_text"] = l2_normalize(np.stack(list(self._image_text.embed(texts)))).tolist()
        for kind, vecs in out.items():
            if any(len(v) != DIMS[kind] for v in vecs):
                raise RuntimeError(f"{kind}: unexpected vector size")
        return out

    def embed_documents(self, texts: list[str]) -> list[list[float]]:
        """Text vectors for stored chunks and item map documents (same model as text queries)."""
        if not texts:
            return []
        vecs = l2_normalize(np.stack(list(self._text.embed(texts, batch_size=32))))
        if vecs.shape[1] != DIMS["text"]:
            raise RuntimeError("text: unexpected vector size")
        return vecs.tolist()

    def embed_images(self, paths: list[str]) -> list[list[float]]:
        """SigLIP 2 image vectors (768) for frames and screenshots, same space as image_text queries."""
        if not paths:
            return []
        if self._image is None:  # loaded on first use, so text-only workers start faster
            from fastembed import ImageEmbedding

            self._image = ImageEmbedding(IMAGE_MODEL)
        vecs = l2_normalize(np.stack(list(self._image.embed(paths))))
        if vecs.shape[1] != DIMS["image_text"]:
            raise RuntimeError("image: unexpected vector size")
        return vecs.tolist()


class HashEmbedder:
    """Deterministic stand-in for the real models: feature hashing of word tokens (no downloads).

    For local development and automated tests only, where the model files cannot be fetched. Texts that
    share words get similar vectors, so search, filters, time queries and tenant checks can be tested end
    to end; it says nothing about real recall quality (docs/18 section 5). Enabled with
    EMBEDDINGS_PROVIDER=hash; refused when HYPERMIND_ENV=production.
    """

    models = {"text": "hash-384", "image_text": "hash-768"}

    def __init__(self) -> None:
        if os.environ.get("HYPERMIND_ENV", "").lower() == "production":
            raise RuntimeError("EMBEDDINGS_PROVIDER=hash is for development and tests only")

    @staticmethod
    def _vec(text: str, dims: int) -> list[float]:
        v = np.zeros(dims, dtype=np.float32)
        tokens = re.findall(r"\w+", text.lower()) or ["_empty_"]
        for tok in tokens:
            h = int.from_bytes(hashlib.blake2b(tok.encode(), digest_size=8).digest(), "big")
            v[h % dims] += 1.0 if (h >> 63) & 1 else -1.0
        return v.tolist()

    def embed_queries(self, texts: list[str], kinds: list[Kind]) -> dict[str, list[list[float]]]:
        return {k: l2_normalize(np.array([self._vec(t, DIMS[k]) for t in texts])).tolist() for k in set(kinds)}

    def embed_documents(self, texts: list[str]) -> list[list[float]]:
        if not texts:
            return []
        return l2_normalize(np.array([self._vec(t, DIMS["text"]) for t in texts])).tolist()

    def embed_images(self, paths: list[str]) -> list[list[float]]:
        if not paths:
            return []
        # Images hash by file content, so identical frames match and nothing else does.
        out = []
        for p in paths:
            with open(p, "rb") as f:
                out.append(self._vec(hashlib.sha256(f.read()).hexdigest(), DIMS["image_text"]))
        return l2_normalize(np.array(out)).tolist()


def make_embedder() -> Embedder:
    """The real models by default; the hash stand-in only when asked for."""
    if os.environ.get("EMBEDDINGS_PROVIDER", "").lower() == "hash":
        return HashEmbedder()
    return FastEmbedEmbedder()
