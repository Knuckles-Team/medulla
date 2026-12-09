#!/bin/sh
# MEDULLA-CONTRACT-R079.1: print the compiler-cache size (integer GiB) that fits the cache
# filesystem, so one checkout builds on a modest laptop and scales up on a build server.
#
#   export SCCACHE_CACHE_SIZE="$(scripts/sccache_env.sh)G"
#   eval "$(scripts/sccache_env.sh --export)"
#   scripts/sccache_env.sh [--cache-dir P] [--fraction F] [--floor-gib N] [--reserve-gib N]
#                          [--free-gib N] [--export]
#
# size = max(floor, min(free x fraction, free - reserve)); defaults fraction 0.25, floor 2,
# reserve 10. free is the free space of the filesystem holding the cache dir (df on the cache
# dir, or --free-gib / MEDULLA_SCCACHE_FREE_GIB); the floor wins when the reserve would push
# the size below it. The ceiling is always set, so the cache's eviction is always bounded.
# MEDULLA_SCCACHE_FRACTION, MEDULLA_SCCACHE_FLOOR_GIB, MEDULLA_SCCACHE_RESERVE_GIB and
# MEDULLA_SCCACHE_CACHE_DIR override the defaults, as MEDULLA_JOBS_RAM_GIB does for R074.6.
fraction=0.25
floor_gib=2
reserve_gib=10
free_arg=""
cache_dir="${MEDULLA_SCCACHE_CACHE_DIR:-${SCCACHE_DIR:-$HOME/.cache/sccache}}"
do_export=0
bad() {
  echo "SCCACHE_ENV_BAD_ARGUMENT: $1" >&2
  exit 2
}
within() { # value lo hi
  case "$1" in '' | *[!0-9]*) return 1 ;; esac
  [ "$1" -ge "$2" ] && [ "$1" -le "$3" ]
}
decimal() { # value lo hi
  case "$1" in '' | *[!0-9.]* | *.*.*) return 1 ;; esac
  awk -v x="$1" -v lo="$2" -v hi="$3" 'BEGIN { exit !(x >= lo && x <= hi) }'
}
# Env defaults first, so an explicit argument always wins.
[ -n "${MEDULLA_SCCACHE_FRACTION:-}" ] && fraction="$MEDULLA_SCCACHE_FRACTION"
[ -n "${MEDULLA_SCCACHE_FLOOR_GIB:-}" ] && floor_gib="$MEDULLA_SCCACHE_FLOOR_GIB"
[ -n "${MEDULLA_SCCACHE_RESERVE_GIB:-}" ] && reserve_gib="$MEDULLA_SCCACHE_RESERVE_GIB"
while [ "$#" -gt 0 ]; do
  case "$1" in
    --cache-dir) [ -n "${2:-}" ] || bad "--cache-dir needs a path"; cache_dir="$2"; shift 2 ;;
    --fraction) decimal "${2:-}" 0.05 1 || bad "--fraction needs 0.05 to 1"; fraction="$2"; shift 2 ;;
    --floor-gib) within "${2:-}" 0 64 || bad "--floor-gib needs 0 to 64"; floor_gib="$2"; shift 2 ;;
    --reserve-gib) within "${2:-}" 0 64 || bad "--reserve-gib needs 0 to 64"; reserve_gib="$2"; shift 2 ;;
    --free-gib) within "${2:-}" 0 1048576 || bad "--free-gib needs 0 to 1048576"; free_arg="$2"; shift 2 ;;
    --export) do_export=1; shift ;;
    *) bad "unknown argument $1" ;;
  esac
done
if [ -n "$free_arg" ]; then
  free="$free_arg"
elif [ -n "${MEDULLA_SCCACHE_FREE_GIB:-}" ]; then
  free="$MEDULLA_SCCACHE_FREE_GIB"
else
  dir="$cache_dir"
  while [ ! -d "$dir" ] && [ "$dir" != "/" ]; do dir=$(dirname "$dir"); done
  [ -d "$dir" ] || { echo "SCCACHE_ENV_NO_CACHE_DIR: $cache_dir" >&2; exit 1; }
  free=$(df -Pk "$dir" | awk 'NR == 2 { print int($4 / 1048576) }')
  [ -n "$free" ] || { echo "SCCACHE_ENV_NO_FREE_SPACE: $dir" >&2; exit 1; }
fi
size=$(awk -v free="$free" -v frac="$fraction" -v floor="$floor_gib" -v reserve="$reserve_gib" 'BEGIN {
  capped = free * frac
  room = free - reserve
  m = (capped < room) ? capped : room
  n = (m < floor) ? floor : m
  printf "%d\n", int(n)
}')
if [ "$do_export" -eq 1 ]; then
  echo "export SCCACHE_CACHE_SIZE=${size}G"
else
  echo "$size"
fi
