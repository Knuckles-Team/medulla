# Release day

These are the commands for one release of `medulla`, in the order in which they run. One build makes the files. The same bytes are tested, approved and published. The rules are in `MEDULLA-CONTRACT-R070.13`, `.15` and `.16`, and in `PIPE-RELEASE-R029.7` of the pipelines repository.

Set these values first. The commands below use them. `VERSION` is the version in `Cargo.toml`.

```bash
VERSION=3.3.6
REPO=Knuckles-Team/medulla
COMMIT="$(git rev-parse HEAD)"          # the final commit, on a clean checkout
RC="v$VERSION-rc.1"
publish() { uvx --from "git+https://github.com/Knuckles-Team/pipelines@main" pipelines-hook release-publish "$@"; }
```

## 1. Bring the final commit to main

The full validation of this exact commit is green. Push it as it is. Do not squash: `release.yml` uses a workflow of this repository at a fixed commit, and that commit must stay on `main`.

```bash
git push origin "$COMMIT:refs/heads/main"
gh api "repos/$REPO/commits/$COMMIT/status" --jq '.statuses[] | select(.context == "CI required") | .state'
gh run list -R "$REPO" --workflow ci.yml --commit "$COMMIT" --json event,conclusion
cargo --locked xtask verify-release-tag --pins
```

Go on when `CI required` is a success for this commit and the last command ends without an error. A success counts only when the checks behind it really passed.

## 2. Push the candidate tag

```bash
git tag -a "$RC" -m "medulla $VERSION, candidate 1" "$COMMIT"
git push origin "refs/tags/$RC"
gh run list -R "$REPO" --workflow release.yml --branch "$RC" --event push
RUN=...                                  # the number of this run
```

The run builds everything once and publishes nothing. The x86_64 wheel builds on our own runner, and only for a tag that the release operator pushes. Make sure that this runner is free.

- A job stopped because of the runner, and the code is good: **Re-run failed jobs** is allowed.
- Never use **Re-run all jobs**. It can make a second candidate set, and the version tag then refuses with `CANDIDATE_SET_AMBIGUOUS`.
- The code is at fault: repair it, go back to step 1 with the new commit, and push `-rc.2`. Never move or delete a tag.

The macOS wheel builds in the same run. It holds up nothing.

## 3. Download the candidate set

Go on when the job `Freeze the candidate set` is green. GitHub keeps the set for 90 days.

```bash
gh run download "$RUN" -R "$REPO" -n candidate-set -D set
(cd set && sha256sum -c SHA256SUMS)
python3 -c 'import json; c = json.load(open("set/candidate.json")); print(c["commit"], c["version"], c.get("follows"))'
```

The commit and the version must be those of this release. Do not change, add or rename a file in `set`.

The set holds one symbol file for each wheel, `symbols-<platform>-<build-id>.tar.zst`. The servers carry no symbols, so without this file nobody can read a crash of this release. `candidate.json` names wheel, symbol file and build-id under `symbols`, and `publish record` refuses a set without them (`SYMBOLS_MISSING`). Keep the symbol files with the release records under their names, and check that the copy is whole:

```bash
KEEP=...                                 # the folder of this release in the release records
cp set/symbols-*.tar.zst set/candidate.json set/SHA256SUMS "$KEEP/"
(cd "$KEEP" && grep symbols- SHA256SUMS | sha256sum -c -)
```

The version tag also attaches them to the GitHub release (step 7). Our own copy stays, because the artifacts of the run end after 90 days.

## 4. Smoke test

Run the smoke test in the cluster with exactly these files: the x86_64 wheel from `set`, and the image from `set/medulla-server.oci.tar`.

```bash
skopeo copy --all --preserve-digests "oci-archive:set/medulla-server.oci.tar" "docker://<private registry>/medulla-server:$VERSION-rc.1"
```

The digest of the running image must be a digest from `candidate.json`. The smoke test writes `smoke.json`. The Windows wheel, the arm64 wheel and the arm64 image were started, killed and started again by their build jobs. `candidate.json` holds these proofs. Each of these jobs also runs `scripts/release_client_signing.py` with the installed wheel: the client must sign the same bytes as the 3.3.5 client. Run it once more with the x86_64 wheel from `set`, from a folder outside the repository:

```bash
python -I <repository>/scripts/release_client_signing.py
```

## 5. Record the result

Name each file that follows later, with the date of the decision from `.github/release-follows.json`. Without a file that follows, leave out `--follows`.

```bash
publish record --set set --smoke smoke.json --out evidence.json \
  --follows "medulla-$VERSION-cp39-abi3-macosx_11_0_arm64.whl=2026-12-22" \
  --follows "medulla-$VERSION.tar.gz=2026-12-22"
```

## 6. Sign off

The command shows how each file was proven and which files are missing. Read this before you approve. When another person gave the approval, `--note` keeps the words and the time.

```bash
publish sign-off --set set --evidence evidence.json --by "<name>" --note "<who approved, when, in which words>"
```

## 7. Push the version tag

The version tag comes **after the sign-off and before the publication**. The publication makes the draft of the GitHub release public, and only the run of this tag makes that draft. The tag goes on the same commit as the candidate tag.

```bash
git tag -a "v$VERSION" -m "medulla $VERSION" "$COMMIT"
git push origin "refs/tags/v$VERSION"
gh run list -R "$REPO" --workflow release.yml --branch "v$VERSION" --event push
gh release view "v$VERSION" -R "$REPO" --json isDraft,assets --jq '.isDraft, .assets[].name'
```

This run builds nothing. Only the first job and `GitHub release of the finished candidate set` run. Go on when the draft exists and lists the symbol files of Linux and Windows. A refusal names its reason, for example `CANDIDATE_SET_MISSING`. The tag also starts CI and the documentation site, so the site can name the new version before the package index has it. Do the next two steps without a long pause.

## 8. Look, then publish

The credentials come from the secret store, into the environment of this one command. Never write them into a command line or a file. The look needs `GH_TOKEN`. The publication also needs `PYPI_API_TOKEN`, `DOCKER_USERNAME` and `DOCKER_PASSWORD`.

```bash
publish run --set set --evidence evidence.json
publish run --set set --evidence evidence.json --execute
```

The first command changes nothing and prints each step as `already done` or `would do`. The second does the open steps in this order: package index, images, image tags, GitHub release. When it stops, repeat the same command. Finished steps stay as they are.

## 9. Check what the public gets

```bash
uv run --isolated --no-project --refresh --with "medulla==$VERSION" python -c 'import importlib.metadata as m; print(m.version("medulla"))'
docker buildx imagetools inspect "<image name in candidate.json>:$VERSION"
gh api "repos/$REPO/releases/latest" --jq .tag_name
```

The digest of the image is `images.index` from `candidate.json`, and the last command prints the new tag.

## 10. The files that follow

The macOS wheel and the source archive are a second set of the same candidate run, the artifact `follow-set`. It exists when the macOS job and the job `Freeze the files that follow` are green. This can be days later. The run may then need **Re-run failed jobs**, which is allowed.

```bash
gh run download "$RUN" -R "$REPO" -n follow-set -D follow
(cd follow && sha256sum -c SHA256SUMS)
```

This set has a smoke test, a record and a sign-off of its own. Its build job proves the macOS wheel. The smoke test installs the source archive and names it under `tested`. The set holds the symbol file of the macOS wheel; keep it as in step 3. Then use the commands of steps 5, 6 and 8 with `--set follow`, a file `evidence-follow.json` and no `--follows`. There is no new tag, no image and no GitHub release, so only `PYPI_API_TOKEN` is needed.
