# Builds the drust program and the page renderer.
#
#   docker build -t drust .                      the program (the last stage)
#   docker build --target renderer -t drust-renderer .
#
# Every base image is pinned by its digest, so the same commit builds the same
# image. The README says how to update them.
#
# See "Running in production" in the README, and deploy/compose.yaml.

# --- The frontend: browser files, and the program that renders pages on the server.
FROM node:24-slim@sha256:57701ab7c5e907b8a28c043c4ae5dad66156fc2016bc05602f07d688cf2c0202 AS frontend
WORKDIR /app
COPY frontend/package.json frontend/package-lock.json ./
RUN npm ci --no-fund --no-audit
COPY frontend/ ./
RUN npm run build

# --- The program. The queries were checked when the code was written, and their
# answers are saved in .sqlx, so building needs no database.
FROM rust:1.101-slim-trixie@sha256:80ef3a39857119e38e07dec5b547e64e0834a0454a94786fd3b4addf82d18f97 AS build
ENV SQLX_OFFLINE=true CARGO_TERM_COLOR=never CARGO_PROFILE_RELEASE_STRIP=true
# The image has no .git, so `drust --version` gets the commit from here:
#   docker build --build-arg DRUST_COMMIT=$(git rev-parse --short=12 HEAD) .
ARG DRUST_COMMIT=
WORKDIR /src
COPY Cargo.toml Cargo.lock ./
COPY crates crates
COPY .sqlx .sqlx
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/src/target \
    cargo build --release --locked -p drust --bin drust \
    && install -D target/release/drust /out/drust \
    && mkdir -p /out/data/media

# --- The page renderer: one JavaScript file, which needs nothing else.
# Distroless: Node.js and the C library, a user that is not root (uid 65532),
# and no shell, npm or package manager. Its entrypoint is node.
FROM gcr.io/distroless/nodejs24-debian13:nonroot@sha256:5fdb66b60fd1637afb585b529db7d4a3c58df77d6deecae93e6fb918844497fe AS renderer
COPY --from=frontend /app/dist/ssr/ssr.js /app/ssr.js
USER nonroot
EXPOSE 13714
CMD ["/app/ssr.js"]

# --- What runs. It is the last stage, so it is what `docker build .` makes.
# Distroless: the C library and certificates (for email and S3 over TLS), a
# user that is not root (uid 65532), and no shell.
FROM gcr.io/distroless/cc-debian13:nonroot@sha256:147226966a55b5d45e282d5c504872f2b0abcc2ef2a3a7eba44f8e175f872bdd AS drust
COPY --from=build --chown=65532:65532 /out/data /data
COPY --from=build /out/drust /usr/local/bin/drust
# The renderer (dist/ssr) has its own image.
COPY --from=frontend /app/dist/assets /app/frontend/dist/assets
COPY --from=frontend /app/dist/.vite /app/frontend/dist/.vite
ENV ADDRESS=0.0.0.0:3000 \
    FRONTEND_DIST=/app/frontend/dist \
    MEDIA_DIR=/data/media
USER nonroot
EXPOSE 3000
ENTRYPOINT ["drust"]
