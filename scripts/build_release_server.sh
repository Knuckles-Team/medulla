#!/usr/bin/env bash
# Build the release `medulla-server` executable for the wheel being built and
# copy it to dist-server-bin/, where the folded-wheel action injects it into the
# medulla wheel as medulla/_bin/medulla-server (cargo xtask inject-server-binary).
#
# On Linux the folded-wheel action sources this inside the manylinux container
# of the engine wheel build (after the linker setup), so the server links
# against the same glibc baseline as the extension modules. On macOS and Windows
# it runs natively. A binary already present in dist-server-bin/ is reused, so
# the reproduction pass of a dispatch builds the server once.

# cargo reads CARGO_ENCODED_RUSTFLAGS INSTEAD OF RUSTFLAGS, and every release
# job sets the encoded variable before this script runs: the identity-neutral
# path remaps of configure_rust_path_remap.py go there first, and the linker
# selectors (configure_arm64_linker.sh, configure_macos_linker.sh) append
# their -Clink-arg flags there too. A plain RUSTFLAGS append from this script
# would be silently dropped by cargo. EVIDENCED (MEDULLA-CONTRACT-R066.3):
# dispatch run 48157884012 linked the aarch64 server with NEEDED libduckdb.so
# and no RUNPATH at all -- the same build's failing rustc invocation carried
# the remap flags and no link-arg -- and the packaged server then exited 127
# in the wheel smoke test because it could not resolve the library shipping
# beside it. Append to whichever variable cargo reads, one \x1f-separated
# rustc argument at a time, exactly like the linker selectors do.
medulla_append_rustc_link_arg() {
    local flag="$1"
    if [ -n "${CARGO_ENCODED_RUSTFLAGS:-}" ]; then
        export CARGO_ENCODED_RUSTFLAGS="${CARGO_ENCODED_RUSTFLAGS}"$'\x1f'"${flag}"
    else
        export RUSTFLAGS="${RUSTFLAGS:+$RUSTFLAGS }${flag}"
    fi
}

medulla_build_release_server() {
    local target exe lib target_dir out=dist-server-bin
    target="${MEDULLA_WHEEL_TARGET:-$(rustc -vV | sed -n 's/^host: //p')}"
    [ -n "$target" ] || { echo 'cannot determine the server target' >&2; return 1; }
    exe=medulla-server
    case "$target" in *-windows-*) exe=medulla-server.exe ;; esac
    if [ -f "$out/$exe" ]; then
        echo "reusing $out/$exe"
        return 0
    fi
    (
        # The fat-LTO, one-codegen-unit link outgrows the hosted ARM64 Linux,
        # macOS and Windows runners; those targets link with thin LTO and
        # parallel codegen. EVIDENCED (MEDULLA-CONTRACT-R070.4): the nightly
        # wheel-cache windows leg died at the fat-LTO link with "rustc-LLVM
        # ERROR: out of memory" after about three hours (main CI run
        # 47901908382, job 146916861561, exit 0xc000001d), and the v3.3.5
        # release cancelled the same link at its cap, so 3.3.4 and 3.3.5
        # shipped no Windows wheel. Every workflow builds the server through
        # this one script for its target, both passes alike, so the bound
        # cannot desynchronise a reproducibility pair.
        case "$target" in
            aarch64-unknown-linux-gnu | *-apple-darwin | *-windows-*)
                export CARGO_PROFILE_RELEASE_SERVER_LTO=thin
                export CARGO_PROFILE_RELEASE_SERVER_CODEGEN_UNITS=16
                ;;
        esac
        # The GNU build-id is the identity the symbol file keeps (MEDULLA-CONTRACT-R060.1).
        case "$target" in
            *-unknown-linux-*)
                medulla_append_rustc_link_arg "-Clink-arg=-Wl,--build-id=sha1"
                ;;
        esac
        # The embedded analytical database links a prebuilt, checksum-pinned library
        # (MEDULLA-CONTRACT-R066.2); it ships beside the server (R066.3), so the
        # server finds it through its own directory.
        # MEDULLA_DUCKDB_ARCHIVE names an already downloaded archive: the offline cross
        # build verifies it against the same pin instead of downloading it
        # (MEDULLA-CONTRACT-R070.5).
        duckdb_dir="$(python3 "$(dirname "${BASH_SOURCE[0]}")/fetch_duckdb_lib.py" --target "$target" --out "$PWD/dist-duckdb-lib" ${MEDULLA_DUCKDB_ARCHIVE:+--archive "$MEDULLA_DUCKDB_ARCHIVE"})" || exit 1
        export DUCKDB_LIB_DIR="$duckdb_dir" DUCKDB_INCLUDE_DIR="$duckdb_dir"
        unset DUCKDB_STATIC DUCKDB_DOWNLOAD_LIB
        case "$target" in
            *-unknown-linux-*) medulla_append_rustc_link_arg "-Clink-arg=-Wl,-rpath,\$ORIGIN" ;;
            *-apple-darwin) medulla_append_rustc_link_arg "-Clink-arg=-Wl,-rpath,@loader_path" ;;
        esac
        # MEDULLA_CARGO_BUILD replaces the build command for a cross build of a Windows
        # target from Linux (MEDULLA-CONTRACT-R070.5); every other caller leaves it unset.
        read -r -a cargo_build <<< "${MEDULLA_CARGO_BUILD:-cargo build}"
        "${cargo_build[@]}" --locked --profile release-server --features full,ast-extended,source-duckdb,dataframe \
            --bin medulla-server --target "$target"
    ) || return 1
    target_dir="${CARGO_TARGET_DIR:-}"
    if [ -z "$target_dir" ]; then
        target_dir="$(cargo metadata --no-deps --format-version 1 \
            | sed -n 's/.*"target_directory":"\([^"]*\)".*/\1/p')"
    fi
    if command -v cygpath >/dev/null 2>&1; then
        target_dir="$(cygpath -u "$target_dir")"
    fi
    mkdir -p "$out" || return 1
    cp "$target_dir/$target/release-server/$exe" "$out/$exe" || return 1
    chmod 0755 "$out/$exe" || return 1
    # The prebuilt library travels with the server (MEDULLA-CONTRACT-R066.3).
    case "$target" in
        *-windows-*) lib=duckdb.dll ;;
        *-apple-darwin) lib=libduckdb.dylib ;;
        *) lib=libduckdb.so ;;
    esac
    cp "$PWD/dist-duckdb-lib/$lib" "$out/$lib" || return 1
    chmod 0644 "$out/$lib" || return 1
    # Split the debug information into dist-server-symbols/ and strip the shipped
    # binary; the build-id stays in both (MEDULLA-CONTRACT-R060.1).
    case "$target" in
        *-windows-*) cp "$target_dir/$target/release-server/medulla_server.pdb" "$out/medulla-server.pdb" 2>/dev/null || true ;;
    esac
    MEDULLA_SYMBOL_TARGET="$target" bash "$(dirname "${BASH_SOURCE[0]}")/split_release_symbols.sh" "$out/$exe" dist-server-symbols || return 1
    rm -f "$out/medulla-server.pdb"
    ls -l "$out/$exe"
}
medulla_build_release_server || { return 1 2>/dev/null || exit 1; }
