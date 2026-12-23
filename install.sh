#!/bin/sh
# Installs inn, and any components named after it.
#   curl -fsSL https://github.com/innatical/cli/releases/latest/download/install.sh | sh
#   curl -fsSL https://github.com/innatical/cli/releases/latest/download/install.sh | sh -s -- os ship
set -eu

RELEASES=https://github.com/innatical/cli/releases/latest/download

die() {
    printf 'error: %s\n' "$*" >&2
    exit 1
}

fetch() {
    curl -fsSL --retry 3 -o "$tmp/$1" "$RELEASES/$1" || die "couldn't download $RELEASES/$1"
}

main() {
    command -v curl >/dev/null 2>&1 || die "curl is required"
    case "$(uname -s)-$(uname -m)" in
        Darwin-*) asset=inn-macos-universal ;;
        Linux-x86_64) asset=inn-linux-x86_64 ;;
        Linux-aarch64) asset=inn-linux-aarch64 ;;
        *) die "inn doesn't run on $(uname -s) $(uname -m)" ;;
    esac
    # innaticalOS comes with its own inn, which its updates replace.
    if [ "$(uname -s)" = Linux ] && [ -e /usr/local/bin/innos ]; then
        die "this machine runs innaticalOS, which already has inn"
    fi

    tmp=$(mktemp -d)
    trap 'rm -rf "$tmp"' EXIT
    echo "Downloading inn"
    fetch SHA256SUMS
    fetch "$asset"
    expected=$(awk -v name="$asset" '$2 == name { print $1 }' "$tmp/SHA256SUMS")
    if command -v sha256sum >/dev/null 2>&1; then
        actual=$(sha256sum "$tmp/$asset")
    else
        actual=$(shasum -a 256 "$tmp/$asset")
    fi
    [ -n "$expected" ] && [ "${actual%% *}" = "$expected" ] || die "the download doesn't match its checksum"

    dir=$HOME/.local/bin
    [ "$(id -u)" != 0 ] && [ ! -w /usr/local/bin ] || dir=/usr/local/bin
    mkdir -p "$dir"
    chmod 755 "$tmp/$asset"
    cp "$tmp/$asset" "$dir/.inn.new"
    mv -f "$dir/.inn.new" "$dir/inn"
    echo "Installed inn to $dir."
    case ":$PATH:" in
        *":$dir:"*) ;;
        *) echo "Add $dir to your PATH to use it." ;;
    esac
    if [ $# -gt 0 ]; then
        "$dir/inn" add "$@"
    else
        echo "Run 'inn help' to see what you can add."
    fi
}

main "$@"
