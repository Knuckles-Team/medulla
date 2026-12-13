#!/bin/sh
# MEDULLA-CONTRACT-R074.10: print the cargo job count for a release or LTO build inside a
# CPU-limited cgroup, or nothing when the cgroup has no CPU quota.
#
#   jobs = min(cpu quota, floor(memory limit / MEDULLA_RELEASE_GIB_PER_JOB GiB))
#
# The per-job figure is the measured peak resident memory of the heaviest rustc unit of the
# nightly release build, link included, plus a margin; the measurement and its run are
# recorded in the row. Amended 2026-12-13 (R074.10): the landed figure has never been
# measured — the `measure-rustc-memory` dispatch of
# .github/workflows/nightly-decide-budgets.yml and
# .github/workflows/nightly-work-item-budgets.yml is what measures it; when that run
# completes, the run that measured the figure is recorded here. The memory limit is the cgroup memory.max, or host memory when that
# is unbounded. MEDULLA_CGROUP_ROOT and MEDULLA_MEMINFO name the files to read (the test
# points them at fixtures).
set -eu
MEDULLA_RELEASE_GIB_PER_JOB=8
root=${MEDULLA_CGROUP_ROOT:-/sys/fs/cgroup}
meminfo=${MEDULLA_MEMINFO:-/proc/meminfo}
read -r quota period < "$root/cpu.max" 2>/dev/null || exit 0
[ "$quota" = max ] && exit 0
jobs=$(( quota / period ))
mem=max
read -r mem < "$root/memory.max" 2>/dev/null || true
if [ "$mem" = max ]; then
  mem=$(( $(awk '/^MemTotal:/ {print $2}' "$meminfo") * 1024 ))
fi
mem_jobs=$(( mem / (MEDULLA_RELEASE_GIB_PER_JOB * 1024 * 1024 * 1024) ))
[ "$mem_jobs" -lt "$jobs" ] && jobs=$mem_jobs
[ "$jobs" -ge 1 ] && echo "$jobs"
exit 0
