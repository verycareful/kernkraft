#!/usr/bin/env bash
# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

# Builds the Skia that 32-bit ARM Android links, which rust-skia does not
# publish, and packs it as the published archives are packed. Run it again
# for every update of skia-bindings, with the constants below brought to the
# new release, then add the line it prints to
# crates/kernkraft-scene/skia.sha256 and attach the archive to the release
# that scripts/fetch-skia.sh downloads it from.
#
# Usage: scripts/build-skia-armv7.sh <folder>
#
# <folder> holds the sources, the build and the archive. It must be new or
# empty, so that nothing left from an earlier build reaches the archive. It
# takes about 4 GB.
#
# Needs: ANDROID_NDK naming NDK r28c, git, python3, ninja, cargo with the
# armv7-linux-androideabi target, and these hosts: github.com,
# chromium.googlesource.com, skia.googlesource.com,
# chrome-infra-packages.appspot.com and the crate registry.

set -euo pipefail

# The commit of rust-skia's Skia that the tag named by skia-bindings stands
# for. Git checks every file against it, and Skia's DEPS names each of its
# own sources by commit.
SKIA_COMMIT=be6e1e7c0e0aa59be3cc8fd280ea479ce2c3f000
# The SHA-256 of the gn that the Skia commit's bin/fetch-gn downloads for
# x86_64 Linux, taken from the first download.
GN_SHA256=8fa12442a4d0fc4d754e89ec732aa015cdaf8d4bcbbedf68468c652531ea482c
# NDK r28c, as its source.properties names it.
NDK_REVISION=28.2.13676358

TARGET=armv7-linux-androideabi
# The lowest Android the apps run on, and the one the published Android
# archives are built for.
API_LEVEL=26

root="$(cd "$(dirname "$0")/.." && pwd)"

fail() {
    echo "build-skia-armv7: $*" >&2
    exit 1
}

[[ $# -eq 1 ]] || fail "usage: scripts/build-skia-armv7.sh <folder>"
[[ -n ${ANDROID_NDK:-} ]] || fail "set ANDROID_NDK to the folder of NDK r28c"
properties="$ANDROID_NDK/source.properties"
[[ -f $properties ]] || fail "$ANDROID_NDK is not an NDK: it has no source.properties"
revision="$(sed -n 's/^Pkg\.Revision *= *//p' "$properties")"
[[ $revision == "$NDK_REVISION" ]] || fail "the NDK is revision $revision, not $NDK_REVISION (r28c)"

mkdir -p -- "$1"
work="$(cd "$1" && pwd)"
[[ -z $(ls -A -- "$work") ]] || fail "$work is not empty"

# The release of skia-bindings that the workspace pins.
release="$(sed -n 's/^skia-bindings = .*version = "=\([0-9.]*\)".*/\1/p' "$root/Cargo.toml")"
[[ -n $release ]] || fail "Cargo.toml pins no exact version of skia-bindings"

# Anything here that the environment sets would change what is built.
unset SKIA_BINARIES_URL SKIA_DEBUG SKIA_GN_ARGS SKIA_LIBRARY_SEARCH_PATH SKIA_USE_SYSTEM_LIBRARIES \
    SKIA_NINJA_COMMAND FORCE_SKIA_BUILD SDKROOT SDKTARGETSYSROOT CC CXX CLANGCC CLANGCXX CFLAGS CXXFLAGS

# A crate of its own with the features kernkraft asks of skia-safe, without
# no-compile, and the workspace's versions of everything it builds with.
mkdir -p -- "$work/crate/src"
cat >"$work/crate/Cargo.toml" <<EOF
[package]
name = "skia-armv7"
version = "0.0.0"
edition = "2021"
publish = false

[workspace]

[dependencies]
skia-safe = { version = "=$release", default-features = false, features = [
    "binary-cache", "embed-icudtl", "gl", "jpeg", "pdf", "vulkan",
] }
EOF
: >"$work/crate/src/lib.rs"
cp -- "$root/Cargo.lock" "$work/crate/Cargo.lock"

bindings="$(cargo metadata --format-version 1 --manifest-path "$work/crate/Cargo.toml" | python3 -I -c '
import json, os, sys
for package in json.load(sys.stdin)["packages"]:
    if package["name"] == "skia-bindings":
        print(os.path.dirname(package["manifest_path"]))
')"
[[ -n $bindings ]] || fail "cargo did not name the folder of skia-bindings"
# The archive's key starts with the rust-skia commit the crate was published
# from, and the Skia tag is in the crate's metadata.
read -r rust_skia tag <<<"$(python3 -I -c '
import json, re, sys
commit = json.load(open(sys.argv[1]))["git"]["sha1"][:20]
tag = re.search(r"^skia = \"([^\"]+)\"", open(sys.argv[2]).read(), re.M).group(1)
print(commit, tag)
' "$bindings/.cargo_vcs_info.json" "$bindings/Cargo.toml")"

skia="$work/skia"
git init -q "$skia"
git -C "$skia" fetch -q --depth 1 https://github.com/rust-skia/skia.git "$tag"
git -C "$skia" checkout -q FETCH_HEAD
commit="$(git -C "$skia" rev-parse HEAD)"
[[ $commit == "$SKIA_COMMIT" ]] || fail "Skia's $tag is $commit, not the pinned $SKIA_COMMIT"

(cd "$skia" && GIT_SYNC_DEPS_SKIP_EMSDK=1 python3 tools/git-sync-deps)
sum="$(sha256sum -- "$skia/bin/gn")"
[[ ${sum%% *} == "$GN_SHA256" ]] || fail "$skia/bin/gn did not match its checksum"

toolchain="$ANDROID_NDK/toolchains/llvm/prebuilt/linux-x86_64"
clang="$toolchain/bin/armv7a-linux-androideabi$API_LEVEL-clang"
# Skia's build takes "clang" from PATH, and bindgen takes libclang.
export PATH="$toolchain/bin:$PATH"
export LIBCLANG_PATH="$toolchain/lib"
export SKIA_SOURCE_DIR="$skia"
export SKIA_GN_COMMAND="$skia/bin/gn"
export CC_armv7_linux_androideabi="$clang"
export CXX_armv7_linux_androideabi="$clang++"
export AR_armv7_linux_androideabi="$toolchain/bin/llvm-ar"
# Skia's headers name their own file in assertions: without this the archive
# would hold the path of the folder it was built in.
export CXXFLAGS_armv7_linux_androideabi="-ffile-prefix-map=$skia=skia"
export CARGO_TARGET_DIR="$work/target"

cargo build --release --target "$TARGET" --manifest-path "$work/crate/Cargo.toml"

outputs=("$work/target/$TARGET/release/build/"skia-bindings-*/out/skia/libskia.a)
[[ ${#outputs[@]} -eq 1 && -f ${outputs[0]} ]] || fail "the build left no single libskia.a"
output="$(dirname "${outputs[0]}")"

key="$rust_skia-$TARGET-ganesh-gl-jpegd-jpege-pdf-vulkan"
stage="$work/stage/skia-binaries"
mkdir -p -- "$stage"
cp -- "$output/libskia.a" "$output/libskia-bindings.a" "$output/bindings.rs" "$stage/"
cp -- "$skia/LICENSE" "$stage/LICENSE_SKIA"
# The archive is redistributed, so it carries the licences of all it holds.
cp -- "$root/crates/kernkraft-scene/LICENSES/skia-archive.txt" "$stage/LICENSES.txt"
printf '%s' "$release" >"$stage/tag.txt"
printf '%s' "$key" >"$stage/key.txt"
chmod 755 "$stage"
chmod 644 "$stage"/*

archive="$work/skia-binaries-$key.tar.gz"
# Names in order, and no times or owners: the same files make the same archive.
tar --sort=name --mtime=@0 --owner=0 --group=0 --numeric-owner --format=ustar \
    -C "$work/stage" -cf - skia-binaries | gzip -n -9 >"$archive"

echo "build-skia-armv7: the line for crates/kernkraft-scene/skia.sha256:" >&2
(cd "$work" && sha256sum "$(basename "$archive")")
