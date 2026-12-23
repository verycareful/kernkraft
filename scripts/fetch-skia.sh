#!/usr/bin/env bash
# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)

# Downloads the compiled Skia that kernkraft-scene links and checks each archive
# against its SHA-256 in crates/kernkraft-scene/skia.sha256. An archive that
# does not match is deleted and the script fails, so only a checked file is ever
# left in the folder.
#
# Usage: scripts/fetch-skia.sh [target...]; the default is this machine's own
# target. Prints the one line the build needs, on standard output:
#
#   SKIA_BINARIES_URL=file://<folder>/skia-binaries-{key}.tar.gz
#
# so that `export "$(scripts/fetch-skia.sh)"` in a shell, or
# `scripts/fetch-skia.sh >> "$GITHUB_ENV"` in a workflow, sets it.
#
# SKIA_ARCHIVE_DIR: the folder, default ~/.cache/kernkraft/skia (XDG_CACHE_HOME
# is honoured). SKIA_DOWNLOAD_BASE: where every archive is downloaded from,
# default the rust-skia release, and for 32-bit ARM Android, which rust-skia
# does not publish, this repository's release of the archive that
# scripts/build-skia-armv7.sh builds. A mirror is as good, since the pins
# decide.

set -euo pipefail

# The release of rust-skia the pins were taken from: the version of
# skia-bindings in Cargo.toml.
SKIA_RELEASE=0.159.0

root="$(cd "$(dirname "$0")/.." && pwd)"
pins="$root/crates/kernkraft-scene/skia.sha256"
folder="${SKIA_ARCHIVE_DIR:-${XDG_CACHE_HOME:-$HOME/.cache}/kernkraft/skia}"
published="https://github.com/rust-skia/skia-binaries/releases/download/$SKIA_RELEASE"
own="https://github.com/verycareful/kernkraft/releases/download/skia-$SKIA_RELEASE"

fail() {
    echo "fetch-skia: $*" >&2
    exit 1
}

# Prints the checksum and the name of the archive pinned for target $1.
pin_for() {
    awk -v target="-$1-" '!/^#/ && NF == 2 && index($2, target) { print $1, $2 }' "$pins"
}

# Prints where the archive of target $1 is downloaded from.
base_for() {
    if [[ -n ${SKIA_DOWNLOAD_BASE:-} ]]; then
        echo "$SKIA_DOWNLOAD_BASE"
    elif [[ $1 == armv7-linux-androideabi ]]; then
        echo "$own"
    else
        echo "$published"
    fi
}

matches() {
    local sum
    sum="$(sha256sum -- "$1")"
    [[ ${sum%% *} == "$2" ]]
}

targets=("$@")
if [[ ${#targets[@]} -eq 0 ]]; then
    host="$(rustc -vV | sed -n 's/^host: //p')"
    [[ -n $host ]] || fail "rustc did not name this machine's target; pass it as an argument"
    targets=("$host")
fi

mkdir -p -- "$folder"
folder="$(cd "$folder" && pwd)"

partial=
trap '[[ -z $partial ]] || rm -f -- "$partial"' EXIT

for target in "${targets[@]}"; do
    pin="$(pin_for "$target")"
    [[ -n $pin ]] || fail "no pin for $target in $pins"
    [[ $pin != *$'\n'* ]] || fail "more than one pin for $target in $pins"
    read -r sum name <<<"$pin"
    file="$folder/$name"

    if [[ -e $file ]]; then
        if ! matches "$file" "$sum"; then
            rm -f -- "$file"
            fail "$file did not match its checksum and was deleted. A build may have unpacked it:" \
                "run 'cargo clean -p skia-bindings -p kernkraft-scene' in that build, then this script again"
        fi
        continue
    fi

    echo "fetch-skia: downloading $name" >&2
    base="$(base_for "$target")"
    partial="$(mktemp "$folder/.download.XXXXXX")"
    curl -fsSL --retry 3 -o "$partial" "$base/$name" || fail "could not download $base/$name"
    matches "$partial" "$sum" || fail "$base/$name did not match its checksum and was deleted"
    mv -- "$partial" "$file"
    partial=
done

printf 'SKIA_BINARIES_URL=file://%s/skia-binaries-{key}.tar.gz\n' "$folder"
