# Python worker. Build from the repository root:  docker build -f services/worker/Dockerfile -t hypermind-worker .
# Not built in the sandbox (no container runtime). Model files are downloaded on first start into /models: mount a volume there.
FROM python:3.11-slim-bookworm
RUN apt-get update && apt-get install -y --no-install-recommends libgl1 libglib2.0-0 nodejs ca-certificates \
    && rm -rf /var/lib/apt/lists/* && pip install --no-cache-dir uv==0.13.12 \
    && useradd --system --uid 10001 --create-home hypermind && mkdir /models && chown hypermind /models
WORKDIR /app/services/worker
COPY services/worker/pyproject.toml services/worker/uv.lock services/worker/.python-version ./
COPY services/worker/src src
RUN uv sync --frozen --no-dev
USER hypermind
ENV PATH="/app/services/worker/.venv/bin:$PATH" PYTHONUTF8=1 WORKER_HOST=0.0.0.0 WORKER_PORT=8081 \
    FASTEMBED_CACHE_PATH=/models/fastembed WHISPER_CACHE=/models/whisper YTDLP_JS_RUNTIME=node HYPERMIND_ENV=production
EXPOSE 8081
# Never publish 8081: it is the private embed endpoint the API calls with X-Internal-Key.
CMD ["hypermind-worker"]
