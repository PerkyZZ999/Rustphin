#!/usr/bin/env bash
# Builds the download of a release: build.sh <tag> <output folder>.
# The archive unpacks over ~/.local or /usr/local. It holds no path of the
# computer that built it, and it stops if one is found.
set -euo pipefail
tag=$1
here=$(cd "$(dirname "$0")" && pwd)
mkdir -p "$2"
out=$(cd "$2" && pwd)
name=rustphin-${tag#v}-x86_64-linux
work=$(mktemp -d "$out/work.XXXXXX")
trap 'rm -rf "$work"' EXIT

mkdir "$work/src"
git -C "$(git -C "$here" rev-parse --show-toplevel)" archive "$tag" | tar -x -C "$work/src"
cd "$work/src"

cc -O2 -fPIC -c "$here/glibc.c" -o "$work/glibc.o"
cargo_home=${CARGO_HOME:-$HOME/.cargo}
maps=("$work/src=/rustphin" "$work/target=/target" "$cargo_home=/cargo" "$(rustc --print sysroot)=/rust" "$HOME=/home")
RUSTFLAGS="-C strip=symbols -C link-arg=$work/glibc.o"
for symbol in acosf asinf atan2f; do RUSTFLAGS+=" -C link-arg=-Wl,--wrap=$symbol"; done
CFLAGS=
# The last matching prefix wins, so the widest goes first.
for ((i = ${#maps[@]} - 1; i >= 0; i--)); do
  RUSTFLAGS+=" --remap-path-prefix=${maps[i]}"
  CFLAGS+=" -ffile-prefix-map=${maps[i]}"
done
export RUSTFLAGS CFLAGS CXXFLAGS=$CFLAGS CARGO_TARGET_DIR=$work/target
cargo build --locked --release --package rustphin

root=$work/$name
doc=$root/share/doc/rustphin
install -Dm755 "$work/target/release/rustphin" "$root/bin/rustphin"
install -Dm644 assets/rustphin.desktop "$root/share/applications/rustphin.desktop"
install -Dm644 assets/rustphin.svg "$root/share/icons/hicolor/scalable/apps/rustphin.svg"
cp -r assets/icons/hicolor "$root/share/icons/"
install -Dm644 -t "$doc" README.md LICENSE crates/rustphin/icons/LICENSE-LUCIDE crates/rustphin/fonts/OFL-*.txt
cargo about generate --locked --offline --fail -c "$here/about.toml" \
  -m crates/rustphin/Cargo.toml -o "$doc/LICENSES-CRATES.txt" "$here/about.hbs"

if grep -raFl -e "$HOME" -e "$work" "$root"; then
  echo "The files above hold a path of this computer." >&2
  exit 1
fi
tar -C "$work" --owner=0 --group=0 --numeric-owner --sort=name -czf "$out/$name.tar.gz" "$name"
cd "$out" && sha256sum "$name.tar.gz" | tee "$name.tar.gz.sha256"
