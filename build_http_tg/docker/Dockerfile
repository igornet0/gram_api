# syntax=docker/dockerfile:1.7
# Build gram (accounts + embedded-telegram) for Linux with vendored TDLib.
#
# Required buildx contexts:
#   --build-context gram_api=<repo>
#   --build-context tglib=<sibling tglib repo>
# Required secret:
#   --secret id=telegram_toml,src=telegram.toml
#
# Note: apt uses AllowInsecureRepositories as a workaround for Docker Desktop
# "invalid signature" failures under some qemu/desktop installs.

FROM rust:bookworm AS tdlib-build
ENV DEBIAN_FRONTEND=noninteractive
RUN apt-get -o Acquire::AllowInsecureRepositories=true \
            -o Acquire::AllowDowngradeToInsecureRepositories=true \
            update \
 && apt-get install -y --allow-unauthenticated --no-install-recommends \
      cmake gperf git zlib1g-dev libssl-dev ca-certificates \
 && rm -rf /var/lib/apt/lists/*
WORKDIR /src
ARG TDLIB_REF=master
RUN git clone --depth 1 --branch "${TDLIB_REF}" https://github.com/tdlib/td.git
WORKDIR /src/td/build
# Build only libtdjson (skip tests/benchmarks/cli).
# JOBS=1 is safer for linux/amd64 under qemu on Apple Silicon (avoids OOM kills).
ARG JOBS=2
RUN cmake -DCMAKE_BUILD_TYPE=Release \
      -DCMAKE_INSTALL_PREFIX=/opt/tdlib \
      -DTD_ENABLE_LTO=OFF \
      .. \
 && cmake --build . --target tdjson -j"${JOBS}" \
 && mkdir -p /opt/tdlib/lib \
 && find /src/td/build -type f \( -name 'libtdjson.so' -o -name 'libtdjson.so.*' \) -exec cp -a {} /opt/tdlib/lib/ \; \
 && find /src/td/build -type l -name 'libtdjson.so*' -exec cp -a {} /opt/tdlib/lib/ \; \
 && ls -la /opt/tdlib/lib \
 && test -n "$(ls /opt/tdlib/lib/libtdjson.so* 2>/dev/null)"

FROM rust:bookworm AS gram-build
ENV DEBIAN_FRONTEND=noninteractive
RUN apt-get -o Acquire::AllowInsecureRepositories=true \
            -o Acquire::AllowDowngradeToInsecureRepositories=true \
            update \
 && apt-get install -y --allow-unauthenticated --no-install-recommends \
      pkg-config zlib1g-dev libssl-dev ca-certificates \
 && rm -rf /var/lib/apt/lists/*
COPY --from=tdlib-build /opt/tdlib /opt/tdlib
COPY --from=gram_api . /src/gram_api
COPY --from=tglib . /src/tglib
WORKDIR /src/gram_api
ENV TDLIB_DIR=/opt/tdlib
ENV TDLIB_LIB_DIR=/opt/tdlib/lib
ENV PKG_CONFIG_PATH=/opt/tdlib/lib/pkgconfig
RUN --mount=type=secret,id=telegram_toml,dst=/run/secrets/telegram.toml,required=true \
    --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/usr/local/cargo/git \
    --mount=type=cache,target=/src/gram_api/target \
    GRAM_TELEGRAM_TOML=/run/secrets/telegram.toml \
      cargo build --release --bin gram --features accounts,embedded-telegram \
    && cp -a target/release/gram /tmp/gram \
    && chmod 755 /tmp/gram

FROM debian:bookworm-slim AS bundle
ENV DEBIAN_FRONTEND=noninteractive
RUN apt-get -o Acquire::AllowInsecureRepositories=true \
            -o Acquire::AllowDowngradeToInsecureRepositories=true \
            update \
 && apt-get install -y --allow-unauthenticated --no-install-recommends \
      patchelf libssl3 zlib1g ca-certificates \
 && rm -rf /var/lib/apt/lists/*
COPY --from=gram-build /tmp/gram /stage/bin/gram
COPY --from=tdlib-build /opt/tdlib/lib /stage/lib-td
COPY --from=gram_api Cargo.toml /stage/Cargo.toml
COPY pack-linux.sh /stage/pack-linux.sh
WORKDIR /stage
RUN chmod +x pack-linux.sh && ./pack-linux.sh

FROM scratch AS export
COPY --from=bundle /out /
