# syntax=docker/dockerfile:1

# Web build of the frontend
FROM node:22-bookworm-slim AS web
WORKDIR /app
COPY package.json package-lock.json ./
RUN npm ci
COPY tsconfig.json vite.config.ts index.html ./
COPY src ./src
COPY web-public ./web-public
RUN npm run build:web

# Server. The repo layout is kept: the crate includes ../../src-tauri/src/*.rs.
# Do not add -C target-cpu=native: the NAS CPU has no AVX.
FROM rust:1-bookworm AS server
WORKDIR /app
COPY server/Cargo.toml server/Cargo.lock ./server/
COPY server/src ./server/src
COPY src-tauri/src ./src-tauri/src
RUN cargo build --release --locked --manifest-path server/Cargo.toml

FROM node:22-bookworm-slim
ARG CLAUDE_CODE_VERSION=2.1.358
RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates \
    && rm -rf /var/lib/apt/lists/*
# Claude Code is not in the image: it is Anthropic's software, not ours to redistribute in a
# public image. start.sh downloads it into the data volume on the first start.
ENV POPSEARCH_CLAUDE_VERSION=$CLAUDE_CODE_VERSION POPSEARCH_CLAUDE_DIR=/data/claude-code
ENV PATH=/data/claude-code/$POPSEARCH_CLAUDE_VERSION/bin:$PATH
COPY server/start.sh /app/start.sh
COPY LICENSE THIRD-PARTY-NOTICES.txt /usr/share/doc/popsearch/
COPY --from=server /app/server/target/release/popsearch-server /usr/local/bin/popsearch-server
COPY --from=web /app/dist-web /app/web
RUN mkdir /data && chown node:node /data
ENV DISABLE_AUTOUPDATER=1
ARG POPSEARCH_REVISION=dev
ARG POPSEARCH_BUILT=
ENV POPSEARCH_REVISION=$POPSEARCH_REVISION POPSEARCH_BUILT=$POPSEARCH_BUILT
USER node
EXPOSE 8080
HEALTHCHECK --interval=30s --timeout=5s --start-period=10s --retries=3 \
    CMD ["node", "-e", "fetch('http://127.0.0.1:8080/healthz').then((r) => process.exit(r.ok ? 0 : 1), () => process.exit(1))"]
CMD ["sh", "/app/start.sh"]
