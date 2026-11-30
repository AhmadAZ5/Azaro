#!/usr/bin/env bash
# Builds each grammar DLL into dist/grammars. Usage: ./build-grammars.sh [language...]
set -euo pipefail
cd "$(dirname "$0")"
target="${CARGO_TARGET_DIR:-grammar/target}"
case "$(uname -s)" in MINGW*|MSYS*|CYGWIN*) src=azaro_grammar.dll; ext=dll ;; *) src=libazaro_grammar.so; ext=so ;; esac
mkdir -p dist/grammars
for lang in "${@:-rust python javascript}"; do
  for l in $lang; do
    cargo build --release --manifest-path grammar/Cargo.toml --features "$l"
    cp "$target/release/$src" "dist/grammars/$l.$ext"
    echo "dist/grammars/$l.$ext"
  done
done
