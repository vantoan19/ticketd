# Testing S3 sync storage

The S3 adapter ([ADR 0018](../adr/0018-s3-sync-storage-signed-in-through-the-aws-cli.md)) is tested
on two layers. Neither needs an AWS account.

## Simulator tests

`cargo test -p ticketd-s3 --locked` runs the adapter on a small stateful S3 simulator
(`crates/ticketd-s3/tests/support/s3_sim.rs`). It injects throttling, lost answers, and expired
credentials and checks the exact requests. The crate builds independently of the Workspace core.

`cargo test -p ticketd-core --test integration --locked -- remote_contract:: s3_bucket_check::`
checks the shared storage contract and the Workspace's connection and recovery behavior. Both
suites run offline in the ordinary test suite and in `./scripts/check`.

## Live tests against MinIO

The same contract suite, and tests of what the adapter assumes about a real server (conditional
writes, delete markers and file identity, paging past a thousand versions, ranged reads, multipart upload and resume, names
and hashes in headers), run against a MinIO with Versioning on. They are opt-in: without
`TICKETD_S3_TEST_ENDPOINT` they return at once, so nothing else changes.

With Docker running:

```sh
export TICKETD_S3_TEST_REQUIRED=1   # a missing server fails the run instead of skipping the tests
# Starts MinIO on 127.0.0.1:9000; the tests run only if it started.
variables="$(scripts/minio-test-server start)" && eval "$variables" &&
  cargo test -p ticketd-core --locked --test integration -- remote_contract::live_ s3_live::live_
scripts/minio-test-server stop
```

If the server does not start (an image that cannot be pulled, for example), the script prints no
variables and exits with an error. Evaluating `"$(…)"` directly would hide that: an empty
`eval` succeeds, and the tests would skip.

The tests create the bucket (`ticketd-live-test`, or `TICKETD_S3_TEST_BUCKET`) and turn
Versioning on, and keep each run's data under its own prefix. `TICKETD_S3_TEST_REQUIRED=1` turns
a missing endpoint into a failure, which is how CI runs them. Any S3-compatible server works
when you set `TICKETD_S3_TEST_ENDPOINT`, `TICKETD_S3_TEST_ACCESS_KEY` and
`TICKETD_S3_TEST_SECRET_KEY` yourself; use a throwaway bucket, because the tests write to it.

CI runs them as the `S3 storage (MinIO)` job, part of the `CI result` check. To add a live test,
put it in `crates/ticketd-core/tests/integration/s3_live.rs` (or `remote_contract.rs` for the shared contract)
and name it `live_…`; the job picks it up without a workflow change.

### The pinned MinIO

MinIO's community repository is archived, and its official images can no longer be pulled from Docker Hub or
Quay. `scripts/minio-test-server` pins `bitnamilegacy/minio` 2025.7.23 (MinIO
`RELEASE.2025-07-23T15-54-02Z`) by digest, on purpose: a moving tag would let a server change
break the check. Move the pin only after running the live tests against the new image.

### What MinIO does not cover

On this MinIO, every live test passes: Versioning, `If-None-Match` (also on completing a multipart upload), `If-Match`, SHA-256
checksums, delete markers and version listing behave as the adapter needs. What the live tests
cannot reach stays on the simulator: throttling and server failures, expired and refused
credentials, lost answers, and exact request shapes. AWS S3 itself (virtual-hosted addressing,
regional endpoints, its exact error bodies) is not exercised by any automated test.
