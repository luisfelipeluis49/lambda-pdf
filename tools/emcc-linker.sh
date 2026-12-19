#!/usr/bin/env bash
# Wrapper around emcc that strips -fwasm-exceptions injected by modern rustc (1.93+)
# so linking matches prebuilt rust-skia Emscripten static libraries (emscripten longjmp ABI).
set -euo pipefail

args=()
for arg in "$@"; do
  if [[ "$arg" != "-fwasm-exceptions" ]]; then
    args+=("$arg")
  fi
done

exec emcc "${args[@]}"
