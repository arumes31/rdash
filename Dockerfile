# syntax=docker/dockerfile:1
# rdash: static musl binary in a distroless image.
# Builds natively for the target platform (rust:alpine is musl), so `docker buildx build
# --platform linux/amd64,linux/arm64` works with QEMU locally; CI builds each arch on its
# own native runner instead. Dependencies are cached in their own layer by cargo-chef.

# The builder image is its own stage because Dependabot does not read an image from an ARG. The
# digest keeps the layer cache when the tag is rebuilt. Override: --build-arg RUST_IMAGE=<image>
ARG RUST_IMAGE=rust
FROM rust:1.100.1-alpine3.25@sha256:1906bb6dd3d6de828a5b0707f06fb35c1f1de4e79c3bceb0193df54e7caa6d32 AS rust

FROM ${RUST_IMAGE} AS chef
RUN apk add --no-cache musl-dev \
 && cargo install cargo-chef --locked --version 0.1.78 \
 && cargo install cargo-auditable --locked --version 0.7.8
WORKDIR /src

FROM chef AS planner
COPY . .
RUN cargo chef prepare --recipe-path recipe.json

FROM chef AS builder
COPY --from=planner /src/recipe.json recipe.json
RUN cargo chef cook --release --locked --recipe-path recipe.json
COPY . .
# auditable embeds the crate list in the binary, so SBOMs and scanners see the crates too
RUN cargo auditable build --release --locked --bin rdash \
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
HEALTHCHECK --interval=60s --timeout=5s --start-period=10s --retries=3 CMD ["/rdash", "healthcheck"]
ENTRYPOINT ["/rdash"]
