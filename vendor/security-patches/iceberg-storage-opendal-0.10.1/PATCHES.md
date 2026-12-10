# Local patches to iceberg-storage-opendal 0.10.1

Each patched spot in this directory carries a `medulla patch:` comment.

## Injected HTTP client for S3 storage

**What changed.** S3 storage can be given the HTTP client it sends every request
with, instead of always using opendal's process-wide default client.

- `OpenDalStorageFactory::S3` and `OpenDalStorage::S3` gain an optional field,
  `http_client: Option<opendal::raw::HttpClient>`. It is `#[serde(skip)]`, so the
  serialized form is unchanged and a deserialized value carries no client.
- `OpenDalResolvingStorageFactory::with_s3_http_client(self, client:
  opendal::raw::HttpClient) -> Self` sets the client for the S3 storage the
  resolving factory builds.
- When a client is set, the S3 operator is built with
  `opendal::layers::HttpClientLayer::new(client)`, so object reads, writes and
  credential loading all go through it. With no client set, behaviour is as
  upstream.
- The in-crate tests that build these variants set the new field to `None`.

**Why.** The embedding application uses one TLS provider and configures it
explicitly on each client it builds. It never installs a process-wide default
crypto provider. opendal's default client is built with rustls and no bundled
provider, so without an injection point the only way to make S3 storage work was
to install a process-wide default. Injecting a client the application built
removes that need.

This patch depends on the companion patch in `../opendal-core-0.57.0/PATCHES.md`,
which stops opendal from building its default client when an accessor is built.

**Removal.** This patch is dropped once upstream accepts an equivalent way to give
S3 storage its HTTP client.
