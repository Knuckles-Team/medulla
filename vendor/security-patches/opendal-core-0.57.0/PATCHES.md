# Local patches to opendal-core 0.57.0

Each patched spot carries a `medulla patch:` comment.

## The default HTTP client is built on first request, not on accessor build

**What changed.** `HttpClient::default()` no longer clones the global reqwest
client. It holds a small fetcher that forwards to that global client when it
sends a request, so the global client is built on the first request that uses
it rather than when an accessor is built.

**Why.** Every accessor starts from `AccessorInfo::default()`, which built the
default client, and `HttpClientLayer` builds it again when it swaps the client.
With rustls and no bundled crypto provider, building that client panics unless a
process-wide default provider is installed. An application that injects its own
client through `HttpClientLayer` never sends a request through the default
client, so it no longer needs a process-wide provider.

**Removal.** This patch is dropped once upstream builds the default client
lazily or offers an equivalent.
