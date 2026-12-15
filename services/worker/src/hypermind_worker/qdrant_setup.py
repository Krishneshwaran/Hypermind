"""Qdrant collections and payload indexes (docs/architecture/03-data-model.md section 4).

Idempotent: creates what is missing, never deletes or changes existing collections.
Payload indexes are created before any point is written (filter-aware HNSW, Cloud strict mode).
Each collection is recorded in the Neon table `vector_indexes` (ADR 0008).

Run: uv run python -m hypermind_worker.qdrant_setup   (reads QDRANT_URL, QDRANT_API_KEY, DATABASE_URL)
"""

from __future__ import annotations

import os
from dataclasses import dataclass

from qdrant_client import QdrantClient, models

from hypermind_worker import IMAGE_MODEL, TEXT_MODEL


@dataclass(frozen=True)
class CollectionSpec:
    name: str
    vector_name: str
    dim: int
    model: str
    keyword_fields: tuple[str, ...]
    has_bm25_text: bool


COMMON_KEYWORDS = ("item_id", "item_type", "saved_by")
_SUFFIX = os.environ.get("QDRANT_COLLECTION_SUFFIX", "")

COLLECTIONS = (
    CollectionSpec(f"chunks_v1{_SUFFIX}", "text", 384, TEXT_MODEL, COMMON_KEYWORDS + ("kind",), True),
    CollectionSpec(f"images_v1{_SUFFIX}", "image", 768, IMAGE_MODEL, COMMON_KEYWORDS + ("kind",), False),
    CollectionSpec(f"items_v1{_SUFFIX}", "text", 384, TEXT_MODEL, COMMON_KEYWORDS, False),
)


def ensure_collection(client: QdrantClient, spec: CollectionSpec) -> bool:
    """Create the collection and all payload indexes if missing. Returns True if created."""
    if client.collection_exists(spec.name):
        return False
    client.create_collection(
        collection_name=spec.name,
        vectors_config={spec.vector_name: models.VectorParams(size=spec.dim, distance=models.Distance.COSINE)},
    )
    # Tenant field first: every query filters by team_id (docs/architecture/12-security.md).
    client.create_payload_index(
        spec.name,
        "team_id",
        models.KeywordIndexParams(type=models.KeywordIndexType.KEYWORD, is_tenant=True),
        wait=True,
    )
    for field in spec.keyword_fields:
        client.create_payload_index(spec.name, field, models.PayloadSchemaType.KEYWORD, wait=True)
    client.create_payload_index(spec.name, "created_ts", models.PayloadSchemaType.INTEGER, wait=True)
    if spec.has_bm25_text:
        client.create_payload_index(
            spec.name,
            "text",
            models.TextIndexParams(
                type=models.TextIndexType.TEXT,
                tokenizer=models.TokenizerType.WORD,
                lowercase=True,
                scoring=models.TextScoringParams(type=models.TextScoringType.BM25),
            ),
            wait=True,
        )
    return True


# Filters added by the knowledge pipeline (docs/16 section 8, V36). Created on existing collections too.
EXTRA_INDEXES: dict[str, models.PayloadSchemaType] = {
    "creator": models.PayloadSchemaType.KEYWORD,
    "hashtags": models.PayloadSchemaType.KEYWORD,
    "language": models.PayloadSchemaType.KEYWORD,
    "has_music": models.PayloadSchemaType.BOOL,
    "published_ts": models.PayloadSchemaType.INTEGER,
}


def ensure_indexes(client: QdrantClient) -> list[str]:
    """Adds missing payload indexes to existing collections. Returns what was created."""
    created = []
    for spec in COLLECTIONS:
        if not client.collection_exists(spec.name):
            continue
        have = set(client.get_collection(spec.name).payload_schema)
        wanted = dict(EXTRA_INDEXES)
        if spec.name == f"chunks_v1{_SUFFIX}":
            wanted["speaker"] = models.PayloadSchemaType.KEYWORD
        for field, kind in wanted.items():
            if field not in have:
                client.create_payload_index(spec.name, field, kind, wait=True)
                created.append(f"{spec.name}.{field}")
    return created


def record_in_neon(database_url: str) -> None:
    import psycopg

    with psycopg.connect(database_url) as conn:
        for s in COLLECTIONS:
            conn.execute(
                "INSERT INTO vector_indexes (collection, vector_name, model, dim) VALUES (%s, %s, %s, %s) "
                "ON CONFLICT (collection) DO NOTHING",
                (s.name, s.vector_name, s.model, s.dim),
            )


def main() -> None:
    client = QdrantClient(url=os.environ["QDRANT_URL"], api_key=os.environ["QDRANT_API_KEY"], timeout=30)
    for spec in COLLECTIONS:
        created = ensure_collection(client, spec)
        info = client.get_collection(spec.name)
        print(f"{spec.name}: {'created' if created else 'exists'}; indexes={sorted(info.payload_schema)}")
    print("new indexes:", ensure_indexes(client) or "none")
    record_in_neon(os.environ["DATABASE_URL"])
    print("vector_indexes recorded in Neon")


if __name__ == "__main__":
    main()
