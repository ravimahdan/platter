#!/bin/sh
# Starts Platter, building it first if the code has changed.
#   ./run.sh                    opens on your drives
#   ./run.sh ~/Pictures         opens a folder
#   ./run.sh --add-to-menu      installs it for you and adds it to the applications menu
#   ./run.sh --remove-from-menu takes both away again
set -eu
here=$(cd "$(dirname "$0")" && pwd)

if [ "${1:-}" = "--remove-from-menu" ]; then
    exec "$here/scripts/install.sh" --uninstall
fi

# rustup's compiler first: another toolkit on this computer may bring an older one.
PATH="$HOME/.cargo/bin:$PATH"
export PATH
command -v cargo >/dev/null || { echo "Rust is needed: https://rustup.rs" >&2; exit 1; }
cargo build --release --quiet --locked --manifest-path "$here/Cargo.toml"

if [ "${1:-}" = "--add-to-menu" ]; then
    t=$(mktemp -d)
    trap 'rm -rf "$t"' EXIT
    "$here/scripts/stage.sh" "$t" "" >/dev/null
    cp "$here/scripts/install.sh" "$t/"
    "$t/install.sh"
    exit 0
fi
exec "$here/target/release/platter" "$@"
