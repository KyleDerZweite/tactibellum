FROM rust:1.100-slim AS build
ARG TRUNK_VERSION=v0.22.2
RUN apt-get update && apt-get install -y --no-install-recommends curl ca-certificates \
 && curl -fsSL "https://github.com/trunk-rs/trunk/releases/download/${TRUNK_VERSION}/trunk-x86_64-unknown-linux-gnu.tar.gz" | tar -xz -C /usr/local/bin trunk \
 && rm -rf /var/lib/apt/lists/*
WORKDIR /app
COPY . .
# rustup installs the pinned toolchain and the wasm32 target from rust-toolchain.toml.
RUN rustup show active-toolchain && cd apps/web && trunk build --release --locked

FROM nginx:alpine
COPY --from=build /app/apps/web/dist/ /usr/share/nginx/html/
EXPOSE 80
