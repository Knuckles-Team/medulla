#!/bin/sh
# MEDULLA-CONTRACT-R074.10: print the cargo job count for a release or LTO build inside a
# CPU-limited cgroup, or nothing when the cgroup has no CPU quota.
#
#   jobs = min(cpu quota, floor(memory limit / MEDULLA_RELEASE_GIB_PER_JOB GiB))
#
# The per-job figure is the measured peak resident memory of the heaviest rustc unit of the
# nightly release build, link included, plus a margin; the measurement and its run are
# recorded in the row. The figure comes from the kernel's records of the nightly budget
# builds of 2026-12-17: at 4 jobs in a 32 GiB cgroup, rustc units were killed while still
# growing at up to 10.1 GiB resident. 11 GiB plus the 25 percent margin (3 GiB) is 14 GiB.
# At 2 jobs the runs of 2026-12-20 and 2026-12-21 peaked at 22.3 GiB resident for two units
# together, about 11.2 GiB each, with no kill. They met the six-hour limit before the last
# crates, so those crates are not in the figure.
# The `measure-rustc-memory` dispatch of the nightly budget workflows refines it.
# The memory limit is the cgroup memory.max, or host memory when that
# is unbounded. MEDULLA_CGROUP_ROOT and MEDULLA_MEMINFO name the files to read (the test
# points them at fixtures).
set -eu
MEDULLA_RELEASE_GIB_PER_JOB=14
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
