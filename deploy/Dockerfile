ARG NODE_IMAGE=node:22-bookworm-slim@sha256:c88745c2d38bc82ba20d2bdfdb18423b1d2b8968dbcfc6dbae140044ed14b31e
ARG RUST_IMAGE=rust:1.100.0-trixie@sha256:e84068000361bf3d4a5ba2b7647f62893528b1eb9f847d7a23b493f5ce8ea254
ARG RUNTIME_IMAGE=debian:trixie-slim@sha256:faa19aad47c2bab02ff384beff2e98af8a452d6a089015a639b502e123d48979

FROM ${NODE_IMAGE} AS console
ENV COREPACK_ENABLE_DOWNLOAD_PROMPT=0
WORKDIR /src/console
RUN corepack enable && corepack prepare pnpm@12.29.0 --activate
COPY console/package.json console/pnpm-lock.yaml console/pnpm-workspace.yaml ./
COPY console/playwright/package.json ./playwright/package.json
RUN pnpm install --frozen-lockfile
COPY console/ ./
RUN pnpm build

FROM ${RUST_IMAGE} AS builder
ARG CARGO_BUILD_JOBS=2
ENV CARGO_BUILD_JOBS=${CARGO_BUILD_JOBS}
ENV CARGO_TARGET_DIR=/cargo-target
WORKDIR /src
COPY Cargo.toml Cargo.lock /src/
COPY crates /src/crates
COPY docs /src/docs
COPY --from=console /src/console/dist /src/console/dist
RUN --mount=type=cache,target=/usr/local/cargo/registry,sharing=locked \
    --mount=type=cache,target=/cargo-target,sharing=locked \
    cargo build --release --locked --manifest-path /src/Cargo.toml -p poph -p poph-files --bins \
    && install -D -m 0755 /cargo-target/release/poph /out/poph \
    && install -D -m 0755 /cargo-target/release/poph-extractor /out/poph-extractor \
    && ldd_output="$(ldd /out/poph 2>&1 || true)" \
    && if printf '%s\n' "$ldd_output" | grep -qi onnx; then \
        printf 'poph links a dynamic libonnxruntime; refusing to ship an incomplete binary:\n%s\n' "$ldd_output" >&2; \
        exit 1; \
    fi \
    && /out/poph --version
ENV POPH_DATA_MODELS=/opt/poph/models
RUN /out/poph model install \
    && test -f /opt/poph/models/model_int8.onnx \
    && test -f /opt/poph/models/tokenizer.json

FROM ${RUNTIME_IMAGE}
ARG VERSION=0.1.0
ARG REVISION=unknown
LABEL org.opencontainers.image.title="POP Harness" \
      org.opencontainers.image.description="POP Harness: multi-tenant agent engine" \
      org.opencontainers.image.source="https://github.com/vallewillian-source/pop-harness" \
      org.opencontainers.image.revision="${REVISION}" \
      org.opencontainers.image.version="${VERSION}" \
      org.opencontainers.image.licenses="AGPL-3.0-or-later"
RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates curl \
    && rm -rf /var/lib/apt/lists/* \
    && groupadd --system --gid 10001 poph \
    && useradd --system --uid 10001 --gid poph --no-create-home --shell /usr/sbin/nologin poph \
    && mkdir -p /var/lib/poph /opt/poph/bin /opt/poph/models \
    && chown -R poph:poph /var/lib/poph
COPY --from=builder /out/poph /out/poph-extractor /opt/poph/bin/
COPY --from=builder --chown=poph:poph /opt/poph/models /opt/poph/models
COPY LICENSE THIRD_PARTY_NOTICES.md /opt/poph/
ENV PATH="/opt/poph/bin:${PATH}" \
    POPH_SERVER_ADDRESS=0.0.0.0 \
    POPH_SERVER_PORT=7480 \
    POPH_DATA_DIRECTORY=/var/lib/poph \
    POPH_DATA_MODELS=/opt/poph/models
USER 10001:10001
WORKDIR /var/lib/poph
EXPOSE 7480
VOLUME ["/var/lib/poph"]
HEALTHCHECK --interval=15s --timeout=3s --start-period=30s --retries=5 \
    CMD curl -fsS "http://127.0.0.1:7480/healthz" || exit 1
ENTRYPOINT ["/opt/poph/bin/poph"]
CMD ["serve", "--managed"]
