#!/usr/bin/env bash
set -euo pipefail

ROOT="$(cd "$(dirname "$0")" && pwd)"
cd "$ROOT"

# Prefer self-contained workspace tools/ environment first
if [[ -f "$ROOT/dev_env.sh" ]]; then
  # shellcheck disable=SC1091
  source "$ROOT/dev_env.sh"
elif [[ -f "$ROOT/tools/cargo/env" ]]; then
  # shellcheck disable=SC1091
  source "$ROOT/tools/cargo/env"
elif [[ -f "$HOME/.cargo/env" ]]; then
  # shellcheck disable=SC1091
  source "$HOME/.cargo/env"
fi
export PATH="$PATH:/opt/homebrew/bin:/usr/local/bin"

detect_vulkan_sdk() {
  if [[ -d "$ROOT/tools/vulkan" && ( -f "$ROOT/tools/vulkan/lib/libvulkan.1.dylib" || -f "$ROOT/tools/vulkan/share/vulkan/icd.d/MoltenVK_icd.json" || -f "$ROOT/tools/vulkan/etc/vulkan/icd.d/MoltenVK_icd.json" ) ]]; then
    echo "$ROOT/tools/vulkan"
    return 0
  fi

  if [[ -n "${VULKAN_SDK:-}" && -d "${VULKAN_SDK}" ]]; then
    echo "${VULKAN_SDK}"
    return 0
  fi

  local newest=""
  if [[ -d "$HOME/VulkanSDK" ]]; then
    local candidate
    while IFS= read -r candidate; do
      if [[ -d "$candidate/macOS" && ( -f "$candidate/macOS/lib/libvulkan.1.dylib" || -f "$candidate/macOS/share/vulkan/icd.d/MoltenVK_icd.json" ) ]]; then
        newest="$candidate/macOS"
      fi
    done < <(find "$HOME/VulkanSDK" -mindepth 1 -maxdepth 1 -type d 2>/dev/null | sort)
  fi
  if [[ -n "$newest" ]]; then
    echo "$newest"
    return 0
  fi

  for prefix in /usr/local /opt/homebrew; do
    if [[ -f "$prefix/lib/libvulkan.1.dylib" || -f "$prefix/share/vulkan/icd.d/MoltenVK_icd.json" || -f "$prefix/etc/vulkan/icd.d/MoltenVK_icd.json" ]]; then
      echo "$prefix"
      return 0
    fi
  done

  return 1
}

SDK_ROOT="$(detect_vulkan_sdk || true)"
if [[ -n "$SDK_ROOT" ]]; then
  export VULKAN_SDK="$SDK_ROOT"
  if [[ -d "$VULKAN_SDK/lib" ]]; then
    export DYLD_FALLBACK_LIBRARY_PATH="$VULKAN_SDK/lib${DYLD_FALLBACK_LIBRARY_PATH:+:$DYLD_FALLBACK_LIBRARY_PATH}"
  fi
  if [[ -z "${VK_ICD_FILENAMES:-}" ]]; then
    for icd in \
      "$VULKAN_SDK/share/vulkan/icd.d/MoltenVK_icd.json" \
      "$VULKAN_SDK/etc/vulkan/icd.d/MoltenVK_icd.json" \
      "/opt/homebrew/etc/vulkan/icd.d/MoltenVK_icd.json" \
      "/usr/local/etc/vulkan/icd.d/MoltenVK_icd.json"; do
      if [[ -f "$icd" ]]; then
        export VK_ICD_FILENAMES="$icd"
        break
      fi
    done
  fi
  if [[ -z "${VK_LAYER_PATH:-}" && -d "$VULKAN_SDK/share/vulkan/explicit_layer.d" ]]; then
    export VK_LAYER_PATH="$VULKAN_SDK/share/vulkan/explicit_layer.d"
  fi
fi

TDIR="${CARGO_TARGET_DIR:-$ROOT/target}"
LAUNCHER_BIN=""

if [[ -x "$TDIR/release/tessera_launcher" && -x "$TDIR/release/tessera_client" ]]; then
  LAUNCHER_BIN="$TDIR/release/tessera_launcher"
elif [[ -x "$TDIR/debug/tessera_launcher" && -x "$TDIR/debug/tessera_client" ]]; then
  LAUNCHER_BIN="$TDIR/debug/tessera_launcher"
else
  echo "[Devand] Tessera binaries not found yet — building release binaries first..."
  if ! command -v cargo >/dev/null 2>&1; then
    echo "[Error] Rust (cargo) not found. Run ./scripts/setup_macos.sh first." >&2
    read -r -p "Press Enter to close..."
    exit 1
  fi
  if ! cargo build --workspace --release; then
    echo ""
    echo "[Devand] Build failed. Check the messages above or run ./scripts/setup_macos.sh." >&2
    read -r -p "Press Enter to close..."
    exit 1
  fi
  LAUNCHER_BIN="$TDIR/release/tessera_launcher"
fi

echo "[Devand] Launching Tessera Launcher..."
exec "$LAUNCHER_BIN"
