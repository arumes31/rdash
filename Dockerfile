# syntax=docker/dockerfile:1
# rdash: static musl binary in a distroless image.
# Builds natively for the target platform (rust:alpine is musl), so `docker buildx build
# --platform linux/amd64,linux/arm64` works with QEMU locally; CI builds each arch on its
# own native runner instead. Dependencies are cached in their own layer by cargo-chef.

ARG RUST_IMAGE=rust:1.100.1-alpine3.24

FROM ${RUST_IMAGE} AS chef
# cmake, clang, perl, make: aws-lc-rs (rustls' default provider) builds C/asm code
RUN apk add --no-cache musl-dev cmake clang perl make \
 && cargo install cargo-chef --locked --version 0.1.78
WORKDIR /src

FROM chef AS planner
COPY . .
RUN cargo chef prepare --recipe-path recipe.json

FROM chef AS builder
COPY --from=planner /src/recipe.json recipe.json
RUN cargo chef cook --release --locked --recipe-path recipe.json
COPY . .
RUN cargo build --release --locked --bin rdash \
 && install -D -m 0755 target/release/rdash /out/rdash \
 && mkdir -p /out/config/www

FROM gcr.io/distroless/static-debian13:nonroot
ARG VERSION=dev
ARG REVISION=unknown
LABEL org.opencontainers.image.title="rdash" \
      org.opencontainers.image.description="Heimdall application dashboard rebuilt in Rust; drop-in for linuxserver/heimdall" \
      org.opencontainers.image.source="https://github.com/arumes31/rdash" \
      org.opencontainers.image.url="https://github.com/arumes31/rdash" \
      org.opencontainers.image.licenses="MIT" \
      org.opencontainers.image.version="${VERSION}" \
      org.opencontainers.image.revision="${REVISION}"
COPY --from=builder /out/rdash /rdash
COPY --from=builder --chown=1000:1000 /out/config /config
ENV RDASH_LISTEN=0.0.0.0:80 \
    RDASH_CONFIG=/config
USER 1000:1000
EXPOSE 80
VOLUME /config
# /health is rate limited to 30 requests a minute, as in Heimdall: keep the interval >= 30s
HEALTHCHECK --interval=60s --timeout=5s --start-period=10s --retries=3 CMD ["/rdash", "healthcheck"]
ENTRYPOINT ["/rdash"]
