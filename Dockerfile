FROM debian:bookworm-slim AS tables

RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates curl
WORKDIR /tables
COPY deploy/syzygy.sha256 /tmp/syzygy.sha256
RUN awk '{print $2}' /tmp/syzygy.sha256 | xargs -P 3 -I{} \
    curl -fsS --retry 4 -O https://tablebase.lichess.ovh/tables/standard/3-4-5-wdl/{} \
 && sha256sum --check --quiet /tmp/syzygy.sha256

FROM rust:1.95-bookworm AS builder

WORKDIR /work
COPY Cargo.toml Cargo.lock ./
COPY .cargo .cargo
COPY src src
COPY networks networks
RUN cargo build --release --locked

FROM debian:bookworm-slim

WORKDIR /app

COPY --from=tables /tables /app/syzygy
ENV REQUIN_SYZYGY_PATH=/app/syzygy
COPY --from=builder /work/target/release/requin /app/engines/requin
COPY LICENSE /usr/share/doc/requin/LICENSE

CMD ["/app/engines/requin"]
