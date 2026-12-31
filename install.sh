#!/bin/sh
# Installs the latest stakeout release to ~/.local/bin, or to $INSTALL_DIR if set.
set -eu

repo="jakubbbdev/stakeout"
dir="${INSTALL_DIR:-$HOME/.local/bin}"

fail() {
    echo "error: $1" >&2
    exit 1
}

case "$(uname -m)" in
    x86_64 | amd64) arch="x86_64" ;;
    aarch64 | arm64) arch="aarch64" ;;
    *) fail "unsupported architecture: $(uname -m)" ;;
esac
case "$(uname -s)" in
    Linux) target="$arch-unknown-linux-musl" ;;
    Darwin) target="$arch-apple-darwin" ;;
    *) fail "unsupported system: $(uname -s)" ;;
esac

archive="stakeout-$target.tar.gz"
url="https://github.com/$repo/releases/latest/download"
tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT

echo "Downloading $archive"
curl -fsSL "$url/$archive" -o "$tmp/$archive" || fail "download failed"
curl -fsSL "$url/$archive.sha256" -o "$tmp/$archive.sha256" || fail "checksum download failed"

cd "$tmp"
if command -v sha256sum >/dev/null; then
    sha256sum -c "$archive.sha256" >/dev/null || fail "checksum mismatch"
else
    shasum -a 256 -c "$archive.sha256" >/dev/null || fail "checksum mismatch"
fi

tar -xzf "$archive"
mkdir -p "$dir"
install -m 755 stakeout "$dir/stakeout"
echo "Installed stakeout to $dir"

case ":$PATH:" in
    *":$dir:"*) ;;
    *) echo "Add $dir to your PATH to run it." ;;
esac
