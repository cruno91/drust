# File storage

## On disk (default)

Uploads go to the folder in `MEDIA_DIR`, which is `media` unless you change it. This is the
simplest option, but it only works with a single server. Remember to back the folder up.

## S3, R2 or MinIO

To share uploads between servers, or keep them off the server's disk, set `STORAGE_URL` to a bucket
in S3 or anything that speaks the S3 protocol:

```sh
STORAGE_URL=s3://my-bucket/rustpal   # the folder after the bucket is optional
AWS_ACCESS_KEY_ID=...
AWS_SECRET_ACCESS_KEY=...
AWS_REGION=eu-west-1                 # R2 wants "auto"
AWS_ENDPOINT=https://<account>.r2.cloudflarestorage.com   # leave out for Amazon S3
# AWS_ALLOW_HTTP=true                # only for a MinIO on your own network without TLS
```

The usual `AWS_*` variables of the AWS tools work, and on Amazon an instance role works too.

- **The bucket must already exist.**
- **The bucket is checked at start-up.** Rustpal writes and removes a small file there, and stops
  with the reason if that fails. The message names the bucket, the endpoint and the response, never
  the keys. The status page repeats the check.
- **Existing files aren't moved.** Copy whatever is already in `media` into the bucket before you
  switch. The file names stay the same.

With the Docker Compose deployment, also add the `AWS_*` variables under `rustpal` in
`deploy/compose.yaml`.
