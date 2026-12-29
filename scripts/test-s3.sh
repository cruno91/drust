#!/usr/bin/env bash
# Tests file storage in S3 against a MinIO server that it starts and removes
# again (container rustpal-minio-ops, port 59000). Set MINIO_PORT and
# MINIO_NAME to use others. Needs DATABASE_URL for compiling, as .env has it.
set -euo pipefail
cd "$(dirname "$0")/.."

name=${MINIO_NAME:-rustpal-minio-ops}
port=${MINIO_PORT:-59000}
trap 'docker rm -f "$name" >/dev/null 2>&1 || true' EXIT

docker rm -f "$name" >/dev/null 2>&1 || true
# MinIO no longer publishes images of its own, so this is Chainguard's build.
# A folder in the data directory is a bucket.
docker run -d --name "$name" -p "127.0.0.1:$port:9000" --entrypoint sh cgr.dev/chainguard/minio \
  -c 'mkdir -p /tmp/data/rustpal-test && exec minio server /tmp/data' >/dev/null
for _ in $(seq 1 30); do
  curl -sf -o /dev/null "http://127.0.0.1:$port/minio/health/live" && break
  sleep 1
done

TEST_S3_ENDPOINT="http://127.0.0.1:$port" \
  cargo test -p rustpal-web --bin rustpal -- --ignored
