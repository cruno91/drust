# Builds the Rustpal program and the page renderer.
#
#   docker build -t rustpal .                      the program (the last stage)
#   docker build --target renderer -t rustpal-renderer .
#
# See "Running in production" in the README, and deploy/compose.yaml.

# --- The frontend: browser files, and the program that renders pages on the server.
FROM node:24-slim AS frontend
WORKDIR /app
COPY frontend/package.json frontend/package-lock.json ./
RUN npm ci --no-fund --no-audit
COPY frontend/ ./
RUN npm run build

# --- The program. The queries were checked when the code was written, and their
# answers are saved in .sqlx, so building needs no database.
FROM rust:1-slim-trixie AS build
ENV SQLX_OFFLINE=true CARGO_TERM_COLOR=never CARGO_PROFILE_RELEASE_STRIP=true
WORKDIR /src
COPY Cargo.toml Cargo.lock ./
COPY crates crates
COPY .sqlx .sqlx
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/src/target \
    cargo build --release --locked -p rustpal-web --bin rustpal \
    && install -D target/release/rustpal /out/rustpal \
    && mkdir -p /out/data/media

# --- The page renderer: one JavaScript file, which needs nothing else.
FROM node:24-alpine AS renderer
WORKDIR /app
COPY --from=frontend /app/dist/ssr/ssr.js ./ssr.js
USER node
EXPOSE 13714
CMD ["node", "/app/ssr.js"]

# --- What runs. It is the last stage, so it is what `docker build .` makes.
# Distroless: the C library and certificates (for email and S3 over TLS), a
# user that is not root (uid 65532), and no shell.
FROM gcr.io/distroless/cc-debian13:nonroot AS rustpal
COPY --from=build --chown=65532:65532 /out/data /data
COPY --from=build /out/rustpal /usr/local/bin/rustpal
COPY --from=frontend /app/dist /app/frontend/dist
ENV ADDRESS=0.0.0.0:3000 \
    FRONTEND_DIST=/app/frontend/dist \
    MEDIA_DIR=/data/media
USER nonroot
VOLUME /data/media
EXPOSE 3000
ENTRYPOINT ["rustpal"]
