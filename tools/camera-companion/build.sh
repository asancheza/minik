#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")/../.."
output="${1:-target/Minik Camera Companion.app}"
mkdir -p "$output/Contents/MacOS"
swiftc -swift-version 5 -target "$(uname -m)-apple-macos15.0" -O -framework AppKit -framework AVFoundation \
    -framework Network -framework Security -framework CoreImage -framework ImageIO \
    tools/camera-companion/Protocol.swift tools/camera-companion/main.swift \
    -o "$output/Contents/MacOS/MinikCameraCompanion"
cp tools/camera-companion/Info.plist "$output/Contents/Info.plist"
echo "Built $output (not installed, launched, signed, or granted camera permission)."
