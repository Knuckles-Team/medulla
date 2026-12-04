#!/bin/sh
# MEDULLA-CONTRACT-R074.6: print the parallel cargo job count that fits the machine memory.
#
#   scripts/cargo_jobs.sh [--gib-per-job N] [--reserve-gib N]
#   export CARGO_BUILD_JOBS=$(scripts/cargo_jobs.sh)
#
# jobs = max(1, min(cpus, floor((ram_gib - reserve_gib) / gib_per_job))); defaults 3 and 3.
# ram_gib is the smaller of the machine memory and a numeric cgroup memory.max; the variables
# MEDULLA_JOBS_RAM_GIB and MEDULLA_JOBS_CPUS override both. Release and LTO builds keep the
# 8 GiB per job of .github/actions/cgroup-build-jobs/action.yml.
per_job=3
reserve=3
bad() {
  echo "CARGO_JOBS_BAD_ARGUMENT: $1" >&2
  exit 2
}
within() { # value lo hi
  case "$1" in '' | *[!0-9]*) return 1 ;; esac
  [ "$1" -ge "$2" ] && [ "$1" -le "$3" ]
}
while [ "$#" -gt 0 ]; do
  case "$1" in
    --gib-per-job) within "${2:-}" 1 16 || bad "--gib-per-job needs 1 to 16"; per_job="$2"; shift 2 ;;
    --reserve-gib) within "${2:-}" 0 64 || bad "--reserve-gib needs 0 to 64"; reserve="$2"; shift 2 ;;
    *) bad "unknown argument $1" ;;
  esac
done
if [ -n "${MEDULLA_JOBS_RAM_GIB:-}" ]; then
  ram="$MEDULLA_JOBS_RAM_GIB"
elif [ -r /proc/meminfo ]; then
  ram=$(awk '/^MemTotal:/ { print int($2 / 1048576) }' /proc/meminfo)
  limit=$(cat /sys/fs/cgroup/memory.max 2>/dev/null || echo max)
  case "$limit" in '' | *[!0-9]*) ;; *) [ $((limit / 1073741824)) -lt "$ram" ] && ram=$((limit / 1073741824)) ;; esac
else
  ram=$(($(sysctl -n hw.memsize) / 1073741824))
fi
if [ -n "${MEDULLA_JOBS_CPUS:-}" ]; then
  cpus="$MEDULLA_JOBS_CPUS"
else
  cpus=$(nproc 2>/dev/null || sysctl -n hw.logicalcpu)
fi
jobs=$(((ram - reserve) / per_job))
[ "$jobs" -gt "$cpus" ] && jobs="$cpus"
[ "$jobs" -lt 1 ] && jobs=1
echo "$jobs"
