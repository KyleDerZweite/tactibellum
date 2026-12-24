FROM rust:1.100-slim AS build
ARG TRUNK_VERSION=v0.22.2
RUN apt-get update && apt-get install -y --no-install-recommends curl ca-certificates \
 && curl -fsSL "https://github.com/trunk-rs/trunk/releases/download/${TRUNK_VERSION}/trunk-x86_64-unknown-linux-gnu.tar.gz" | tar -xz -C /usr/local/bin trunk \
 && rm -rf /var/lib/apt/lists/*
WORKDIR /app
COPY . .
# rustup installs the pinned toolchain and the wasm32 target from rust-toolchain.toml.
RUN rustup show active-toolchain && cd apps/web && trunk build --release
# The guide needs the public origin for canonical links and the sitemap. Without it the image
# ships the app only.
ARG GUIDE_BASE_URL=""
RUN if [ -n "$GUIDE_BASE_URL" ]; then \
      cargo run --locked -p tb-guide-site -- --base-url "$GUIDE_BASE_URL" --out apps/web/dist; \
    else \
      echo "GUIDE_BASE_URL is not set. Skipping the tech guide."; \
    fi

FROM nginx:alpine
# Keep the public scheme and port when nginx adds a trailing slash, as in /guide to /guide/.
RUN echo 'absolute_redirect off;' > /etc/nginx/conf.d/redirects.conf
COPY --from=build /app/apps/web/dist/ /usr/share/nginx/html/
EXPOSE 80
