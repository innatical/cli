#!/usr/bin/env bash
# Builds and signs the universal macOS inn and puts it on a draft release for <tag>. Push the tag afterwards; the release
# workflow adds the other builds, install.sh and SHA256SUMS, then publishes it.
#   scripts/release-macos.sh v1.2.3
set -euo pipefail
tag=${1:?usage: scripts/release-macos.sh <tag>}
cd "$(dirname "$0")/.."
version=$(sed -n 's/^version = "\(.*\)"$/\1/p' Cargo.toml | head -n 1)
[ "v$version" = "$tag" ] || { echo "Cargo.toml says $version, not ${tag#v}" >&2; exit 1; }
[ -z "$(git status --porcelain)" ] || { echo "commit your changes first" >&2; exit 1; }
git fetch -q origin
[ "$(git rev-parse HEAD)" = "$(git rev-parse '@{u}')" ] || { echo "push HEAD first, so the tag points at what's built" >&2; exit 1; }

identity=${INN_SIGN_IDENTITY:-Developer ID Application: Innatical LLC (BB35NX5M25)}
security find-identity -v -p codesigning | grep -qF "$identity" || { echo "this Mac doesn't have the certificate \"$identity\"" >&2; exit 1; }

cargo test --locked --workspace
asset=inn-macos-universal
cargo build --locked --release --target aarch64-apple-darwin --target x86_64-apple-darwin
lipo -create -output "target/$asset" target/aarch64-apple-darwin/release/inn target/x86_64-apple-darwin/release/inn
# Never change the identifier or team: the keychain only lets a program with the same ones read what inn saved.
codesign --force --options runtime --timestamp --identifier com.innatical.cli --sign "$identity" "target/$asset"
codesign --verify --strict -R "=anchor apple generic and identifier com.innatical.cli and certificate leaf[subject.OU] = BB35NX5M25" "target/$asset"
"target/$asset" --version

prerelease=$(case "$tag" in *-*) echo --prerelease ;; esac)
if ! gh release view "$tag" >/dev/null 2>&1; then
    gh release create "$tag" --draft --target "$(git rev-parse HEAD)" --title "inn ${tag#v}" --generate-notes $prerelease
fi
gh release upload "$tag" --clobber "target/$asset"
echo "Now push the tag: git tag $tag && git push origin $tag"
