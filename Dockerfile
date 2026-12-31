FROM ghcr.io/jamestjw/oxrequin-syzygy:53e9ece49d87@sha256:04c994d07f0b1cd91d436555b0fd0ad005f1f2ee50db7e938b010d9fce1d5b1e AS tables

FROM rust:1.95-bookworm AS builder

WORKDIR /work
COPY Cargo.toml Cargo.lock ./
COPY .cargo .cargo
COPY src src
COPY networks networks
RUN cargo build --release --locked

FROM debian:bookworm-slim

WORKDIR /app

COPY --from=tables /syzygy /app/syzygy
ENV REQUIN_SYZYGY_PATH=/app/syzygy
COPY --from=builder /work/target/release/requin /app/engines/requin
COPY LICENSE networks/NOTICE.md /usr/share/doc/requin/

CMD ["/app/engines/requin"]
