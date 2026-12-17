#!/usr/bin/env bash
# Test a Windows wheel on a real Windows VM on a Linux KVM host
# (MEDULLA-CONTRACT-R070.8).
#
#   windows_vm_smoke.sh --golden <image.qcow2> --golden-digest <sha256> --wheel <file.whl> \
#       --wheelhouse <dir> --out <dir> [--release-version V] [--python <path in guest>] \
#       [--uefi-code F --uefi-vars-template F] [--memory 8G] [--cpus 4] [--timeout 1800] \
#       [--disk-bus sata|virtio]
#
# Golden image, fresh copy-on-write overlay per test, overlay destroyed afterwards. The VM
# has no network device, no shared folder and no credential. The wheel and its dependency
# wheels reach it on a read-only disc image; the result leaves it on the serial port.
# Exit 0 only when the guest reports SMOKE_RESULT:PASS and every expected check.
set -euo pipefail

here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
golden="" golden_digest="" wheel="" wheelhouse="" out="" release_version="" guest_python=""
uefi_code="" uefi_vars="" memory=8G cpus=4 timeout_s=1800 bus=sata
while [ "$#" -gt 0 ]; do
    case "$1" in
        --golden) golden="$2"; shift 2 ;;
        --golden-digest) golden_digest="$2"; shift 2 ;;
        --wheel) wheel="$2"; shift 2 ;;
        --wheelhouse) wheelhouse="$2"; shift 2 ;;
        --out) out="$2"; shift 2 ;;
        --release-version) release_version="$2"; shift 2 ;;
        --python) guest_python="$2"; shift 2 ;;
        --uefi-code) uefi_code="$2"; shift 2 ;;
        --uefi-vars-template) uefi_vars="$2"; shift 2 ;;
        --memory) memory="$2"; shift 2 ;;
        --cpus) cpus="$2"; shift 2 ;;
        --timeout) timeout_s="$2"; shift 2 ;;
        --disk-bus) bus="$2"; shift 2 ;;
        *) echo "unknown argument: $1" >&2; exit 2 ;;
    esac
done
for name in golden golden_digest wheel wheelhouse out; do
    [ -n "${!name}" ] || { echo "missing --${name//_/-}" >&2; exit 2; }
done
case "$wheel" in *win_amd64.whl) ;; *) echo "WHEEL_NOT_WINDOWS: $wheel" >&2; exit 1 ;; esac
case "$bus" in sata | virtio) ;; *) echo "bad --disk-bus" >&2; exit 2 ;; esac

# The golden image is verified once per call; it is never opened for writing.
actual="$(sha256sum "$golden" | cut -d' ' -f1)"
[ "$actual" = "$golden_digest" ] || { echo "GOLDEN_DIGEST_MISMATCH: $actual" >&2; exit 1; }

# Inputs are proven before any tool is needed, so a wrong input fails the same way anywhere.
for tool in qemu-system-x86_64 qemu-img sha256sum; do
    command -v "$tool" >/dev/null || { echo "TOOL_MISSING: $tool" >&2; exit 1; }
done
iso_tool="$(command -v xorriso || command -v genisoimage || true)"
[ -n "$iso_tool" ] || { echo "TOOL_MISSING: xorriso or genisoimage" >&2; exit 1; }
[ -r /dev/kvm ] && [ -w /dev/kvm ] || { echo "KVM_UNAVAILABLE: /dev/kvm is not usable by this user" >&2; exit 1; }

mkdir -p "$out"
work="$(mktemp -d "$out/vm.XXXXXX")"
cleanup() { rm -rf "$work"; }
trap cleanup EXIT

payload="$work/payload"
mkdir -p "$payload/wheel" "$payload/wheelhouse"
cp "$wheel" "$payload/wheel/"
cp "$wheelhouse"/*.whl "$payload/wheelhouse/"
cp "$here/windows_vm_smoke_guest.ps1" "$payload/smoke.ps1"
python3 - "$payload/params.json" "$release_version" "$guest_python" <<'PY'
import json
import sys

path, version, python = sys.argv[1:4]
params = {}
if version:
    params["release_version"] = version
if python:
    params["python"] = python
open(path, "w", encoding="utf-8").write(json.dumps(params))
PY
case "$iso_tool" in
    *xorriso) xorriso -as mkisofs -quiet -V MEDULLA_SMOKE -J -r -o "$work/payload.iso" "$payload" ;;
    *) genisoimage -quiet -V MEDULLA_SMOKE -J -r -o "$work/payload.iso" "$payload" ;;
esac

qemu-img create -q -f qcow2 -F qcow2 -b "$(readlink -f "$golden")" "$work/overlay.qcow2"
firmware=()
if [ -n "$uefi_code" ]; then
    [ -n "$uefi_vars" ] || { echo "--uefi-code needs --uefi-vars-template" >&2; exit 2; }
    cp "$uefi_vars" "$work/vars.fd"
    firmware=(-drive "if=pflash,format=raw,readonly=on,file=$uefi_code"
        -drive "if=pflash,format=raw,file=$work/vars.fd")
fi
if [ "$bus" = sata ]; then
    disk=(-device ahci,id=ahci -drive "file=$work/overlay.qcow2,if=none,id=d0,format=qcow2"
        -device ide-hd,drive=d0,bus=ahci.0)
else
    disk=(-drive "file=$work/overlay.qcow2,if=virtio,format=qcow2")
fi

serial="$work/serial.log"
set +e
timeout --signal=KILL "${timeout_s}s" qemu-system-x86_64 \
    -enable-kvm -machine q35 -cpu host -smp "$cpus" -m "$memory" \
    "${firmware[@]}" "${disk[@]}" \
    -drive "file=$work/payload.iso,media=cdrom,readonly=on" \
    -nic none -display none -no-reboot -rtc base=utc \
    -serial "file:$serial"
status=$?
set -e

mkdir -p "$out/result"
cp "$serial" "$out/result/serial.log" 2>/dev/null || : > "$out/result/serial.log"
python3 "$here/smoke_receipt.py" "$out/result/serial.log" "$out/result/smoke-receipt.json" \
    "$wheel" "$golden_digest" "$status"
