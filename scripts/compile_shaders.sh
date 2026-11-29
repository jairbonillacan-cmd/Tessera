#!/usr/bin/env bash
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
# shellcheck disable=SC1091
source "$ROOT/dev_env.sh"

SLANGC="$ROOT/tools/slang/bin/slangc"
if [[ ! -x "$SLANGC" ]]; then
  SLANGC="$(command -v slangc || true)"
fi
if [[ -z "$SLANGC" || ! -x "$SLANGC" ]]; then
  echo "[Error] slangc not found in $ROOT/tools/slang/bin/slangc or PATH." >&2
  exit 1
fi

if [[ "$#" -gt 0 ]]; then
  SHADERS=("$@")
else
  SHADERS=(avatar bloom clouds egui line particles post shadow sky voxel water)
fi

mkdir -p "$ROOT/shaders/compiled"
echo "[Tessera] Compiling ${#SHADERS[@]} Slang shader(s) with $SLANGC..."
for name in "${SHADERS[@]}"; do
  base="${name%.slang}"
  "$SLANGC" "$ROOT/shaders/${base}.slang" \
    -I "$ROOT/shaders" \
    -target spirv \
    -profile spirv_1_5 \
    -matrix-layout-column-major \
    -fvk-use-entrypoint-name \
    -O2 \
    -o "$ROOT/shaders/compiled/${base}.spv"
done
echo "[Tessera] Compiled ${#SHADERS[@]} shader(s) into shaders/compiled/*.spv."
