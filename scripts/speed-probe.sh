#!/usr/bin/env bash
# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

# Runs the slide speed probe, on this machine or on a phone over adb, and keeps
# its table in local/outputs/<version>/.
#
# Usage: speed-probe.sh desktop|phone
# For the phone, ANDROID_NDK_HOME names the NDK, and one device with USB
# debugging on is connected.
set -euo pipefail

cd "$(dirname "$0")/.."

# Kern Android's minSdk.
MIN_API=26
TARGET=aarch64-linux-android
ON_PHONE=/data/local/tmp/kern-speed-probe

build=(cargo build --release -p kernkraft-scene --example speed_probe)
# kernkraft-scene links a pinned Skia, one archive for each target.
skia="$(scripts/fetch-skia.sh)"
export "${skia?}"
outputs="local/outputs/$(cat VERSION)"
mkdir -p "$outputs"
out="$outputs/$(date +%Y-%m-%d-%H%M)-speed-${1:-}.txt"

case "${1:-}" in
desktop)
    "${build[@]}"
    target/release/examples/speed_probe >"$out"
    ;;
phone)
    : "${ANDROID_NDK_HOME:?set ANDROID_NDK_HOME to the NDK folder}"
    linker="$ANDROID_NDK_HOME/toolchains/llvm/prebuilt/linux-x86_64/bin/$TARGET$MIN_API-clang"
    skia="$(scripts/fetch-skia.sh "$TARGET")"
    export "${skia?}"
    CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER="$linker" \
        CC_aarch64_linux_android="$linker" \
        "${build[@]}" --target "$TARGET"
    adb push "target/$TARGET/release/examples/speed_probe" "$ON_PHONE"
    adb shell chmod 755 "$ON_PHONE"
    adb shell "$ON_PHONE" >"$out"
    adb shell rm "$ON_PHONE"
    ;;
*)
    echo 'usage: speed-probe.sh desktop|phone' >&2
    exit 2
    ;;
esac

cat "$out"
echo "kept in $out"
