#!/bin/sh
# Installs ionic into ~/.local/bin. No admin rights, no background service:
# that starts only when you run `ionic start`.
set -eu

base="${IONIC_BASE:-__APP_URL__}/releases/latest"
dir="${IONIC_BIN:-$HOME/.local/bin}"

fail() { echo "ionic: $1" >&2; exit 1; }

case "$(uname -s)" in
  Linux) os=unknown-linux-musl ;;
  Darwin) os=apple-darwin ;;
  *) fail "this system isn't supported yet: $(uname -s)" ;;
esac
case "$(uname -m)" in
  x86_64 | amd64) arch=x86_64 ;;
  arm64 | aarch64) arch=aarch64 ;;
  *) fail "this processor isn't supported yet: $(uname -m)" ;;
esac
file="ionic-$arch-$os.tar.gz"

if command -v sha256sum >/dev/null 2>&1; then sum() { sha256sum "$1" | cut -d' ' -f1; }
elif command -v shasum >/dev/null 2>&1; then sum() { shasum -a 256 "$1" | cut -d' ' -f1; }
else fail "sha256sum or shasum is needed to check the download"; fi

tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT

echo "Downloading $file"
curl -fsSL "$base/$file" -o "$tmp/$file" || fail "download failed: $base/$file"
curl -fsSL "$base/SHA256SUMS" -o "$tmp/SHA256SUMS" || fail "could not download the checksums"
want=$(awk -v f="$file" '$2 == f || $2 == "*" f { print $1 }' "$tmp/SHA256SUMS")
[ -n "$want" ] || fail "no checksum listed for $file"
[ "$(sum "$tmp/$file")" = "$want" ] || fail "checksum doesn't match, so nothing was installed"

tar -xzf "$tmp/$file" -C "$tmp" ionic
mkdir -p "$dir"

# The Ionic Framework also has a command called ionic. Never replace one that isn't ours.
name=ionic
other=$(command -v ionic 2>/dev/null || true)
if [ -n "$other" ] && ! "$other" --help 2>/dev/null | grep -q "what your AI agents did without you"; then
  name=ion
  echo "Another ionic is already at $other, so this one is installed as ion."
fi
install -m 755 "$tmp/ionic" "$dir/.ionic-new"
mv -f "$dir/.ionic-new" "$dir/$name"
if [ "$name" = ionic ] && { [ ! -e "$dir/ion" ] || [ -L "$dir/ion" ]; }; then ln -sf ionic "$dir/ion"; fi

echo "Installed $dir/$name"
case ":$PATH:" in
  *":$dir:"*) ;;
  *) echo "Add it to your PATH: export PATH=\"$dir:\$PATH\"" ;;
esac
echo
echo "Next: $name start    track in the background"
echo "      $name          see today"
