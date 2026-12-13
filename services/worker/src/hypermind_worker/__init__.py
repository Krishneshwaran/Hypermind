"""HyperMind Python worker (docs/05-ingestion.md).

Internal HTTP app: `GET /healthz`, `POST /internal/embed` (docs/architecture/04-api-spec.md
section 4) and the LLM proxy `/internal/llm/*` (providers, models, generate). Only the Rust API
calls it, over a private network, with the `X-Internal-Key` header.
"""

from __future__ import annotations

import hmac
import os
from contextlib import asynccontextmanager
from typing import Annotated, Callable, Literal

from fastapi import Depends, FastAPI, Header, HTTPException, Request
from pydantic import BaseModel, Field, field_validator

from hypermind_worker import llm
from hypermind_worker.embeddings import IMAGE_MODEL, TEXT_MODEL, Embedder, Kind

MAX_TEXTS = 64
MAX_CHARS = 2000
MAX_PROMPT_CHARS = 60_000


class GenerateRequest(BaseModel):
    model_config = {"extra": "forbid"}

    provider: Literal["openai", "anthropic", "gemini", "ollama"]
    model: Annotated[str, Field(min_length=1, max_length=200, pattern=r"^[A-Za-z0-9._:/@-]+$")]
    system: Annotated[str, Field(max_length=8000)]
    prompt: Annotated[str, Field(min_length=1, max_length=MAX_PROMPT_CHARS)]
    max_tokens: Annotated[int, Field(ge=16, le=8000)] = 4000


class EmbedRequest(BaseModel):
    model_config = {"extra": "forbid"}

    texts: Annotated[list[str], Field(min_length=1, max_length=MAX_TEXTS)]
    kinds: Annotated[list[Kind], Field(min_length=1, max_length=2)] = ["text"]

    @field_validator("texts")
    @classmethod
    def _check_texts(cls, v: list[str]) -> list[str]:
        for t in v:
            if not t.strip():
                raise ValueError("texts must not be empty or whitespace")
            if len(t) > MAX_CHARS:
                raise ValueError(f"each text must be at most {MAX_CHARS} characters")
        return v

    @field_validator("kinds")
    @classmethod
    def _unique_kinds(cls, v: list[Kind]) -> list[Kind]:
        if len(set(v)) != len(v):
            raise ValueError("kinds must not repeat")
        return v


def create_app(internal_key: str, embedder_factory: Callable[[], Embedder]) -> FastAPI:
    if not internal_key:
        raise ValueError("INTERNAL_KEY must be set")
    key = internal_key.encode()

    @asynccontextmanager
    async def lifespan(app: FastAPI):
        app.state.embedder = embedder_factory()  # load models once, before serving
        yield

    app = FastAPI(title="hypermind-worker", docs_url=None, redoc_url=None, openapi_url=None, lifespan=lifespan)

    def require_key(x_internal_key: Annotated[str | None, Header()] = None) -> None:
        if x_internal_key is None or not hmac.compare_digest(x_internal_key.encode(), key):
            raise HTTPException(status_code=401, detail={"code": "unauthenticated", "message": "invalid internal key"})

    @app.get("/healthz")
    def healthz() -> dict[str, object]:
        return {"status": "ok", "models": {"text": TEXT_MODEL, "image_text": IMAGE_MODEL}}

    @app.post("/internal/embed", dependencies=[Depends(require_key)])
    def embed(body: EmbedRequest, request: Request) -> dict[str, object]:
        embedder: Embedder = request.app.state.embedder
        vectors = embedder.embed_queries(body.texts, body.kinds)
        return {**vectors, "models": {k: embedder.models[k] for k in body.kinds}}

    # LLM proxy for the Rust API (decision D1). Provider keys live only in this process's environment.
    def llm_call(fn: Callable[[], object]) -> object:
        try:
            return fn()
        except ValueError as e:
            raise HTTPException(status_code=400, detail={"code": "invalid_request", "message": str(e)}) from e
        except llm.LlmError as e:
            raise HTTPException(status_code=503, detail={"code": "llm_unavailable", "message": str(e)}) from e

    @app.get("/internal/llm/providers", dependencies=[Depends(require_key)])
    def llm_providers() -> dict[str, object]:
        return {"providers": llm.list_providers()}

    @app.get("/internal/llm/providers/{provider}/models", dependencies=[Depends(require_key)])
    def llm_models(provider: str) -> dict[str, object]:
        return {"models": llm_call(lambda: llm.list_models(provider))}

    @app.post("/internal/llm/generate", dependencies=[Depends(require_key)])
    def llm_generate(body: GenerateRequest) -> dict[str, object]:
        text = llm_call(lambda: llm.generate(body.provider, body.model, body.system, body.prompt,
                                             max_tokens=body.max_tokens))
        return {"text": text}

    return app


def main() -> None:
    import logging
    import threading

    import uvicorn
    from qdrant_client import QdrantClient

    from hypermind_worker.embeddings import FastEmbedEmbedder
    from hypermind_worker.jobs import run_forever

    logging.basicConfig(level=logging.INFO, format="%(asctime)s %(levelname)s %(name)s: %(message)s")
    internal_key = os.environ.get("INTERNAL_KEY", "")
    embedder = FastEmbedEmbedder()  # loaded once, shared by the HTTP app and the job loop
    app = create_app(internal_key, lambda: embedder)

    stop = threading.Event()
    if os.environ.get("WORKER_JOBS", "1") != "0":
        qdrant = QdrantClient(url=os.environ["QDRANT_URL"], api_key=os.environ["QDRANT_API_KEY"], timeout=30)
        threading.Thread(target=run_forever, args=(os.environ["DATABASE_URL"], qdrant, embedder, stop),
                         name="job-loop", daemon=True).start()

    # Internal service: localhost by default (04 section 4).
    host = os.environ.get("WORKER_HOST", "127.0.0.1")
    port = int(os.environ.get("WORKER_PORT", "8081"))
    try:
        uvicorn.run(app, host=host, port=port)
    finally:
        stop.set()