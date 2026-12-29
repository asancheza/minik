#!/bin/bash
# Device-free HOST fixtures only. Does not launch the companion or any listener.
set -euo pipefail
cd "$(dirname "$0")/.."
work=$(mktemp -d "${TMPDIR:-/tmp}/minik-camera-host.XXXXXX")
cleanup() {
    # Only the individual generated files; never recursively remove a broad path.
    rm -f "$work/core" "$work/swift-checks" "$work/synthetic-camera.jpg" \
        "$work/image.o" "$work/libcamera_image.a" "$work/image-check"
    rmdir "$work"
}
trap cleanup EXIT
rustc --edition=2021 --test apps/src/photo_booth.rs -o "$work/core"
"$work/core"
swiftc -swift-version 5 tools/camera-companion/Protocol.swift tools/camera-companion/tests.swift \
    -o "$work/swift-checks"
"$work/swift-checks" "$work/synthetic-camera.jpg"
cc -std=c11 -Os -fno-strict-aliasing -c apps/image/decoder.c -o "$work/image.o"
ar crs "$work/libcamera_image.a" "$work/image.o"
rustc --edition=2021 --cfg 'feature="image-core-only"' tools/camera-image-host.rs \
    -L "$work" -l static=camera_image -l m -o "$work/image-check"
"$work/image-check" "$work/synthetic-camera.jpg"
