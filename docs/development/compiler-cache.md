# Compiler cache on any device

The workspace routes every rustc invocation through sccache (`.cargo/config.toml`).
The cache size is a policy of the device, not of the repository: one checkout
builds on a modest laptop and scales up on a build server with the same code.

## Sizing rule

`scripts/sccache_env.sh` prints the integer GiB for `SCCACHE_CACHE_SIZE`:

    size = max(floor, min(free x fraction, free - reserve))

Defaults: `--fraction 0.25`, `--floor-gib 2`, `--reserve-gib 10`. `free` is the
free space of the filesystem holding the cache directory. The floor wins on a
tiny disk; the fraction caps growth on a big one. Overrides:
`MEDULLA_SCCACHE_FRACTION`, `MEDULLA_SCCACHE_FLOOR_GIB`,
`MEDULLA_SCCACHE_RESERVE_GIB`, `MEDULLA_SCCACHE_FREE_GIB` and
`MEDULLA_SCCACHE_CACHE_DIR` (an explicit argument wins over the env), shaped on
the job-count overrides of `scripts/cargo_jobs.sh`.

    export SCCACHE_CACHE_SIZE="$(scripts/sccache_env.sh)G"    # or:
    eval "$(scripts/sccache_env.sh --export)"

## Host classes

The ceiling is always set: a build environment always exports
`SCCACHE_CACHE_SIZE`, so the cache's eviction is always the bound and the cache
can never balloon past the filesystem's free space. Per-host policy is a
documented env or script argument on that host; the repository code stays
generic.

| Class | Shape | Documented default |
|---|---|---|
| laptop / dev device | 16 GiB memory, about 200 GB disk | the script default — about 30 GiB at about 120 GiB free |
| mid workstation | 32 GiB memory, about 500 GB disk | the script default |
| build server | shared build host | a per-host value within the same rule — the host's own build configuration carries it, in the hundreds of GiB on a large host |

## Shared remote backend (opt-in)

sccache draws from a shared backend when `SCCACHE_REDIS` (Redis) or
`SCCACHE_BUCKET` (object storage) is set. That is the scale-up path whose
aggregate cache grows beyond any single host: a laptop draws a server's hits
without storing them locally. The decision — recorded in the owning spec's
`research.md` under "Compiler cache scale-up" — is: the local disk-aware cache
is the default on every host; the shared backend stays opt-in per host by env;
the local ceiling always bounds any local staging; standing up a shared backend
is a fleet-infrastructure change with its own owner; and no repository code
reads shared-backend state.

## Lean build on a modest device

The recipe that builds and validates this workspace on a 16 GiB / 200 GB
laptop:

1. Build the package you need, with the package's own features — never
   `--all-features` on a laptop.
2. `export CARGO_BUILD_JOBS=$(scripts/cargo_jobs.sh)` — the job count that
   fits the machine memory.
3. `export CARGO_INCREMENTAL=0` beside the compiler cache.
4. `export SCCACHE_CACHE_SIZE="$(scripts/sccache_env.sh)G"` — the floored,
   disk-aware cache of the sizing rule above.
5. Run tests with `--test-threads=4`; the suite deadlocks at higher thread
   counts.

The crate-split program and the dev-loop replay compound the win: fewer crates
to rebuild, and a replay loop that reuses finished work. For the footprint
budgets and the laptop path of the build itself, see the build-footprint
document of MEDULLA-CONTRACT-R074.7, which lands with that row.
