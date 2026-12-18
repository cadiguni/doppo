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
#   # Gera o APK do Android em ./dist-android (sem assinatura: não instala)
#   docker build --target android --output dist-android .
#
#   # ...assinado com a sua chave (sempre a mesma, para atualizar sem desinstalar)
#   DOPPO_KEYSTORE_PASS=... docker build --target android --output dist-android \
#     --secret id=keystore,src=doppo-release.jks --secret id=keystore_pass,env=DOPPO_KEYSTORE_PASS .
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

# ---------- Android: SDK + NDK + alvos do Rust ----------
FROM deps AS android-dev
# Versões que o projeto Android (src-tauri/gen/android) usa.
ARG ANDROID_CMDLINE_TOOLS=17093898
ARG ANDROID_PLATFORM=android-37.0
ARG ANDROID_BUILD_TOOLS=36.0.0
ARG ANDROID_NDK=29.0.14206865
RUN apt-get update && apt-get install -y --no-install-recommends openjdk-21-jdk-headless unzip \
    && rm -rf /var/lib/apt/lists/*
ENV ANDROID_HOME=/opt/android-sdk \
    NDK_HOME=/opt/android-sdk/ndk/${ANDROID_NDK}
RUN curl -fsSL "https://dl.google.com/android/repository/commandlinetools-linux-${ANDROID_CMDLINE_TOOLS}_latest.zip" -o /tmp/tools.zip \
 && mkdir -p $ANDROID_HOME/cmdline-tools \
 && unzip -q /tmp/tools.zip -d $ANDROID_HOME/cmdline-tools \
 && mv $ANDROID_HOME/cmdline-tools/cmdline-tools $ANDROID_HOME/cmdline-tools/latest \
 && rm /tmp/tools.zip \
 && yes | $ANDROID_HOME/cmdline-tools/latest/bin/sdkmanager --licenses > /dev/null \
 && $ANDROID_HOME/cmdline-tools/latest/bin/sdkmanager --install \
      "platform-tools" "platforms;${ANDROID_PLATFORM}" "build-tools;${ANDROID_BUILD_TOOLS}" "ndk;${ANDROID_NDK}" > /dev/null
RUN rustup target add aarch64-linux-android armv7-linux-androideabi x86_64-linux-android i686-linux-android
# A OpenSSL embutida (para o sync no Android) procura um "<alvo>-ranlib"; o NDK só tem o llvm-ranlib.
ENV RANLIB_aarch64_linux_android=${NDK_HOME}/toolchains/llvm/prebuilt/linux-x86_64/bin/llvm-ranlib \
    RANLIB_armv7_linux_androideabi=${NDK_HOME}/toolchains/llvm/prebuilt/linux-x86_64/bin/llvm-ranlib \
    RANLIB_x86_64_linux_android=${NDK_HOME}/toolchains/llvm/prebuilt/linux-x86_64/bin/llvm-ranlib \
    RANLIB_i686_linux_android=${NDK_HOME}/toolchains/llvm/prebuilt/linux-x86_64/bin/llvm-ranlib

# ---------- Android: build do APK ----------
FROM android-dev AS android-build
# aarch64 = quase todo celular atual; armv7 = celulares antigos; x86_64 = emulador.
ARG ANDROID_TARGETS="aarch64 armv7 x86_64"
COPY . .
# Sem cache do target/: o build.rs do Tauri precisa rodar para gerar os
# arquivos do Gradle (tauri.settings.gradle etc.) com os caminhos deste container.
RUN --mount=type=cache,target=/root/.gradle \
    --mount=type=secret,id=keystore \
    --mount=type=secret,id=keystore_pass \
    if [ -s /run/secrets/keystore ]; then \
      printf 'storeFile=/run/secrets/keystore\npassword=%s\n' "$(cat /run/secrets/keystore_pass)" \
        > src-tauri/gen/android/keystore.properties; \
    fi \
 && npx tauri android build --apk $(for t in $ANDROID_TARGETS; do printf -- '--target %s ' "$t"; done) \
 && mkdir -p /out \
 && find src-tauri/gen/android/app/build/outputs/apk -name '*.apk' -exec cp {} /out/ \;

# ---------- saída: só o APK ----------
FROM scratch AS android
COPY --from=android-build /out/ /
