# Rust API. Build from the repository root:  docker build -f services/api/Dockerfile -t hypermind-api .
# (Written in the autonomous run of 2026-12-15; the sandbox had no container runtime, so it has not been built there.)
FROM rust:1-bookworm AS build
WORKDIR /src
COPY services/api/Cargo.toml services/api/Cargo.lock services/api/
COPY services/api/src services/api/src
WORKDIR /src/services/api
RUN cargo build --release --locked

FROM debian:bookworm-slim
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates && rm -rf /var/lib/apt/lists/* \
    && useradd --system --uid 10001 --home-dir /nonexistent --shell /usr/sbin/nologin hypermind
COPY --from=build /src/services/api/target/release/hypermind-api /usr/local/bin/hypermind-api
USER hypermind
ENV HYPERMIND_API_ADDR=0.0.0.0:8080 HYPERMIND_ENV=production RUST_LOG=info
EXPOSE 8080
# The platform's health check should call GET /healthz (process up) and GET /readyz (database, Qdrant, worker reachable).
ENTRYPOINT ["/usr/local/bin/hypermind-api"]
