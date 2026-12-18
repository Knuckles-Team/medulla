# Release runner

## The release process

Every release follows article XXXV of the [organization constitution](https://github.com/Knuckles-Team/pipelines/blob/main/.specify/memory/constitution.md), stated in full in the [release process](https://github.com/Knuckles-Team/pipelines/blob/main/reference/release-process.md). Build on our own build hosts, smoke the sealed files in a Kubernetes prerelease, take the owner's sign-off, and publish only the files whose sha256 the evidence lists. This page records only what differs for the engine.

## What the hosted jobs do

Hosted jobs build only the wheels our own hosts cannot: macOS, Windows and aarch64. They hold no publishing credentials and publish nothing. Pull request events never enter a job on our own build hosts, including pull requests from the same repository and privileged pull request events.

The x86 wheel builds through an immutable reusable workflow. It admits only the canonical repository and owner, a non-deletion push of a release tag and the normal `release.yml` caller. It takes no source or command inputs and inherits no publication secrets. It peels the canonical remote tag, checks out `github.sha` and checks HEAD before it runs any source script.

## What publishes

PyPI publishes from a short-lived job inside the cluster that reads its token from the secret store. The job freezes the filenames, digests and run and source identity of the sealed candidate, rejects conflicting remote files, uploads only the exact files the evidence lists and checks the complete published set. The required Linux x86, Linux ARM64 and Windows wheels and the engine and runtime checks must all be present. Image publication waits for that PyPI verification. Both publication paths recheck the canonical tag against their checkout immediately before the write.

## At release cut

Validate one exact latest main commit, confirm that PyPI and any GitHub release assets hold no conflicting version bytes, coordinate a short merge pause and retarget the version tag with the observed old tag-object lease. Check the peeled remote tag after the push. Use the authenticated route that triggers workflows, not a repository token. This is not an atomic lock across main, tag, CI and publication; a later main advance does not invalidate an unchanged release tag.

Before the cut, resolve the hosted ARM64 memory-pressure diagnostic and validate its bounded build parallelism without relaxing features, link-time optimization or codegen. The source change and focused tests alone do not prove a complete native release.
