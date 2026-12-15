# syntax=docker/dockerfile:1
# Pakt for production: builds the UI and service and delivers a small runtime image.
# Runs on x86_64 (amd64) and ARM (arm64). Build from the project root folder:
#   docker build -f deploy/Dockerfile -t pakt:latest .                          for the own architecture
#   docker build --platform linux/arm64 -f deploy/Dockerfile -t pakt:arm64 .    for another one
# Or via deploy/compose.yaml (builds by itself when needed).
#
# Building always happens natively on the machine that builds (BUILDPLATFORM): the UI is WebAssembly and
# does not depend on an architecture, the service is compiled for the target architecture (TARGETPLATFORM). So
# only the small runtime image needs a foreign architecture (emulation via QEMU, see docs/releases.md).

# ---------------------------------------------------------------- Build
FROM --platform=$BUILDPLATFORM rust:1-trixie AS build
ARG BUILDARCH
ARG TARGETARCH
RUN rustup toolchain install stable --profile minimal --target wasm32-unknown-unknown && rustup default stable

# trunk for the building machine, with checksum from the release.
ARG TRUNK_VERSION=0.22.2
RUN case "$BUILDARCH" in \
        amd64) arch=x86_64 ;; \
        arm64) arch=aarch64 ;; \
        *) echo "trunk is not available for $BUILDARCH" >&2; exit 1 ;; \
    esac \
 && file="trunk-${arch}-unknown-linux-gnu.tar.gz" \
 && url="https://github.com/trunk-rs/trunk/releases/download/v${TRUNK_VERSION}/${file}" \
 && curl -fsSLo "/tmp/${file}" "$url" \
 && echo "$(curl -fsSL "${url}.sha256" | cut -d' ' -f1)  /tmp/${file}" | sha256sum -c - \
 && tar -xzf "/tmp/${file}" -C /usr/local/bin \
 && rm "/tmp/${file}" \
 && trunk --version

# Target architecture of the service; for a foreign architecture the matching cross compiler (ring compiles C).
RUN case "$TARGETARCH" in \
        amd64) triple=x86_64-unknown-linux-gnu; gnu=x86-64; deb=amd64 ;; \
        arm64) triple=aarch64-unknown-linux-gnu; gnu=aarch64; deb=arm64 ;; \
        *) echo "Pakt is built for amd64 and arm64, not for $TARGETARCH" >&2; exit 1 ;; \
    esac \
 && echo "$triple" > /rust-target \
 && rustup target add "$triple" \
 && if [ "$TARGETARCH" != "$BUILDARCH" ]; then \
        apt-get update \
     && apt-get install -y --no-install-recommends "gcc-${gnu}-linux-gnu" "libc6-dev-${deb}-cross" \
     && rm -rf /var/lib/apt/lists/*; \
    fi
# Debian also names compilers natively with a prefix (x86_64-linux-gnu-gcc, aarch64-linux-gnu-gcc): applies in every combination.
ENV CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_LINKER=x86_64-linux-gnu-gcc \
    CC_x86_64_unknown_linux_gnu=x86_64-linux-gnu-gcc \
    CARGO_TARGET_AARCH64_UNKNOWN_LINUX_GNU_LINKER=aarch64-linux-gnu-gcc \
    CC_aarch64_unknown_linux_gnu=aarch64-linux-gnu-gcc

WORKDIR /src
COPY Cargo.toml Cargo.lock rust-toolchain.toml CHANGELOG.md ./
COPY crates ./crates
RUN cd crates/ui && trunk build --release --locked
RUN target="$(cat /rust-target)" \
 && cargo build --release --locked -p server --target "$target" \
 && mkdir -p /out \
 && cp "target/$target/release/server" /out/server

# ---------------------------------------------------------------- Runtime
FROM debian:trixie-slim
LABEL org.opencontainers.image.title="Pakt" \
      org.opencontainers.image.description="Users and permissions" \
      org.opencontainers.image.source="https://github.com/Tytosoft/Pakt"
# Apply security updates of the base image while building (Trivy checks afterwards).
RUN apt-get update \
 && apt-get upgrade -y \
 && apt-get install -y --no-install-recommends ca-certificates tzdata \
 && rm -rf /var/lib/apt/lists/* \
 && useradd --system --uid 10001 --home-dir /data --shell /usr/sbin/nologin pakt \
 && mkdir -p /data /app \
 && chown pakt:pakt /data
COPY --from=build /out/server /app/server
COPY --from=build /src/crates/ui/dist /app/dist
# Signed package of the agent for self-update (tools/agent-sign.sh).
COPY tools/agent/ /app/agent/
# Pakt's own licence (AGPL-3.0, LICENSE) and the licences of third-party components (required when
# distributing, tools/third-party-licenses.py).
COPY LICENSE THIRD-PARTY-LICENSES.txt /app/
ENV PAKT_BIND=0.0.0.0:8080 \
    PAKT_DATA=/data \
    PAKT_DIST=/app/dist \
    TZ=Europe/Berlin
USER pakt
VOLUME ["/data"]
EXPOSE 8080
HEALTHCHECK --interval=30s --timeout=6s --start-period=60s --retries=3 CMD ["/app/server", "healthcheck"]
ENTRYPOINT ["/app/server"]
