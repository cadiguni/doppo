# syntax=docker/dockerfile:1
#
# Ambiente de build reproduzível do Doppo (Linux).
#
# O Doppo é um app desktop/celular, então ele não *roda* dentro do Docker.
# Este Dockerfile serve para compilar e testar sem instalar Rust, Node e as
# bibliotecas do WebKit na sua máquina. Uso:
#
#   # Gera .deb, .rpm e AppImage em ./dist-linux
#   docker build --target export --output dist-linux .
#
#   # Só roda os testes
#   docker build --target test .
#
#   # Shell de desenvolvimento com tudo instalado
#   docker build --target dev -t doppo-dev .
#   docker run --rm -it -v "$PWD":/app doppo-dev

ARG NODE_VERSION=22
ARG UBUNTU_VERSION=24.04

FROM node:${NODE_VERSION}-bookworm-slim AS node

# ---------- ferramentas ----------
FROM ubuntu:${UBUNTU_VERSION} AS dev
ARG RUST_VERSION=stable
ENV DEBIAN_FRONTEND=noninteractive
RUN apt-get update && apt-get install -y --no-install-recommends \
      libwebkit2gtk-4.1-dev build-essential curl wget file ca-certificates \
      libxdo-dev libssl-dev libayatana-appindicator3-dev librsvg2-dev \
      rpm xdg-utils \
    && rm -rf /var/lib/apt/lists/*
ENV RUSTUP_HOME=/usr/local/rustup CARGO_HOME=/usr/local/cargo PATH=/usr/local/cargo/bin:$PATH
RUN curl -fsSL "https://static.rust-lang.org/rustup/dist/$(uname -m)-unknown-linux-gnu/rustup-init" -o /tmp/rustup-init \
 && chmod +x /tmp/rustup-init \
 && /tmp/rustup-init -y --no-modify-path --profile minimal --default-toolchain ${RUST_VERSION} \
 && rm /tmp/rustup-init
COPY --from=node /usr/local/bin/node /usr/local/bin/node
COPY --from=node /usr/local/lib/node_modules /usr/local/lib/node_modules
RUN ln -s ../lib/node_modules/npm/bin/npm-cli.js /usr/local/bin/npm \
 && ln -s ../lib/node_modules/npm/bin/npx-cli.js /usr/local/bin/npx
# AppImage dentro de container: não há FUSE, então extrai e roda.
ENV APPIMAGE_EXTRACT_AND_RUN=1 \
    CARGO_TERM_COLOR=always
WORKDIR /app
CMD ["bash"]

# ---------- dependências (camada em cache) ----------
FROM dev AS deps
COPY package.json package-lock.json ./
RUN npm ci
COPY src-tauri/Cargo.toml src-tauri/Cargo.lock src-tauri/
RUN mkdir -p src-tauri/src && echo "fn main() {}" > src-tauri/src/main.rs && touch src-tauri/src/lib.rs \
 && cd src-tauri && cargo fetch --locked

# ---------- testes ----------
FROM deps AS test
COPY . .
RUN npm run build
RUN --mount=type=cache,target=/app/src-tauri/target \
    cd src-tauri && cargo test --locked

# ---------- build ----------
FROM deps AS build
ARG BUNDLES=deb,rpm,appimage
COPY . .
RUN --mount=type=cache,target=/app/src-tauri/target \
    npx tauri build --bundles ${BUNDLES} \
 && mkdir -p /out \
 && find src-tauri/target/release/bundle -maxdepth 2 -type f \
      \( -name '*.deb' -o -name '*.rpm' -o -name '*.AppImage' \) -exec cp {} /out/ \;

# ---------- saída: só os pacotes ----------
FROM scratch AS export
COPY --from=build /out/ /
