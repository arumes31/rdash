# rust-anything + docker CLI, used by scripts/compat-record.sh and scripts/compat-replay.sh.
# The scripts mount the Docker socket so this container can start the server under test
# on the rdash-compat network and forward the port rust-anything picked to it (servers/run.sh).
FROM docker:29-cli AS dockercli

FROM debian:trixie-slim
ARG RUST_ANYTHING_VERSION=5.2.0
ARG TARGETARCH
RUN apt-get update \
 && apt-get install -y --no-install-recommends ca-certificates curl socat sqlite3 \
 && rm -rf /var/lib/apt/lists/*
RUN set -eu; \
    case "${TARGETARCH:-amd64}" in amd64) t=x86_64-unknown-linux-gnu ;; arm64) t=aarch64-unknown-linux-gnu ;; esac; \
    base="https://github.com/erkamyaman/rust-anything/releases/download/v${RUST_ANYTHING_VERSION}"; \
    f="rust-anything-v${RUST_ANYTHING_VERSION}-${t}.tar.gz"; \
    cd /tmp && curl -fsSLO "$base/$f" && curl -fsSLO "$base/SHA256SUMS"; \
    grep " $f\$" SHA256SUMS | sha256sum -c -; \
    tar xzf "$f"; find /tmp -type f -name rust-anything -exec install -m 0755 {} /usr/local/bin/ \; ; \
    rm -rf /tmp/*; rust-anything --version
COPY --from=dockercli /usr/local/bin/docker /usr/local/bin/docker
WORKDIR /repo
ENTRYPOINT ["rust-anything"]
