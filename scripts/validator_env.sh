#!/usr/bin/env bash
# MEDULLA-CONTRACT-R075.9: the build environment of the shared validator. Source it from every
# validator round and rerun script. It exports CARGO_INCREMENTAL=0 and the job count of
# scripts/cargo_jobs.sh, unsets every compiler-cache variable (MEDULLA-CONTRACT-R056.14 removed
# the compiler cache: a second copy of every artifact for a 0.6 percent saving), and refuses a
# temporary directory that is unset or on a memory filesystem, which build and test temporary
# files exhausted.
export CARGO_INCREMENTAL=0
_validator_env_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
CARGO_BUILD_JOBS="$("$_validator_env_root/scripts/cargo_jobs.sh")" || return 2 2>/dev/null || exit 2
export CARGO_BUILD_JOBS
unset RUSTC_WRAPPER CARGO_BUILD_RUSTC_WRAPPER
for _validator_env_var in $(compgen -e | grep '^SCCACHE_'); do unset "$_validator_env_var"; done
if [ -z "${TMPDIR:-}" ]; then
  echo "VALIDATOR_ENV_TMPDIR_ON_TMPFS: (unset)" >&2
  return 2 2>/dev/null || exit 2
fi
case "$(stat -f -c %T "$TMPDIR" 2>/dev/null)" in
  tmpfs | ramfs)
    echo "VALIDATOR_ENV_TMPDIR_ON_TMPFS: $TMPDIR" >&2
    return 2 2>/dev/null || exit 2
    ;;
esac
unset _validator_env_root _validator_env_var
