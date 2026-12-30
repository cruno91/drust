# Builds the site: the program with the site's modules, and the frontend with
# their pages and the site's own.
#
#   docker build -t my-site .                       the program (the last stage)
#   docker build --target renderer -t my-site-renderer .
#
# Base images are pinned by digest, as in drust's own Dockerfile.

# --- The program. `drust frontend` then gathers drust's frontend and every
# page into /frontend. It runs here because it reads the folders the crates
# were built from, which only exist in this stage.
FROM rust:1.101-slim-trixie@sha256:80ef3a39857119e38e07dec5b547e64e0834a0454a94786fd3b4addf82d18f97 AS build
# drust's queries were checked when it was written, so building needs no database.
ENV SQLX_OFFLINE=true CARGO_TERM_COLOR=never CARGO_PROFILE_RELEASE_STRIP=true
WORKDIR /src
COPY . .
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/usr/local/cargo/git \
    --mount=type=cache,target=/src/target \
    cargo build --release --locked --bin drust \
    && install -D target/release/drust /out/drust \
    && /out/drust frontend /frontend \
    && mkdir -p /out/data/media

# --- The frontend: browser files, and the program that renders pages on the server.
FROM node:24-slim@sha256:57701ab7c5e907b8a28c043c4ae5dad66156fc2016bc05602f07d688cf2c0202 AS frontend
WORKDIR /app
COPY --from=build /frontend/package.json /frontend/package-lock.json ./
RUN npm ci --no-fund --no-audit
COPY --from=build /frontend/ ./
RUN npm run build

# --- The page renderer: one JavaScript file, which needs nothing else.
FROM node:24-alpine@sha256:deb5d6677935319519001805859a80efb24b45a7e9e291f574809f3b938eba6f AS renderer
WORKDIR /app
COPY --from=frontend /app/dist/ssr/ssr.js ./ssr.js
USER node
EXPOSE 13714
CMD ["node", "/app/ssr.js"]

# --- What runs. Distroless: no shell, and a user that is not root.
FROM gcr.io/distroless/cc-debian13:nonroot@sha256:147226966a55b5d45e282d5c504872f2b0abcc2ef2a3a7eba44f8e175f872bdd AS drust
COPY --from=build --chown=65532:65532 /out/data /data
COPY --from=build /out/drust /usr/local/bin/drust
COPY --from=frontend /app/dist/assets /app/frontend/dist/assets
COPY --from=frontend /app/dist/.vite /app/frontend/dist/.vite
# The exported setup, for `drust upgrade --config /config`.
COPY config /config
ENV ADDRESS=0.0.0.0:3000 \
    FRONTEND_DIST=/app/frontend/dist \
    MEDIA_DIR=/data/media
USER nonroot
EXPOSE 3000
ENTRYPOINT ["drust"]
