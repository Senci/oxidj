#!/usr/bin/env bash
# Only fixed modes: never accept a device, mount point or existing image.
set -euo pipefail
usage='Usage: bash scripts/virtual-usb-lab.sh [--directory | --images | --keep-images]'
case "$#:${1:-}" in
    0:) mode=--directory ;;
    1:--directory|1:--images|1:--keep-images) mode=$1 ;;
    1:--help) printf '%s\n' "$usage"; exit 0 ;;
    *) printf 'unsupported argument\n%s\n' "$usage" >&2; exit 2 ;;
esac
if (( EUID == 0 )); then
    printf 'Run as an ordinary user, not root.\n' >&2
    exit 2
fi
umask 077
cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.."
exec python3 -I scripts/virtual_usb_lab.py "$mode"
