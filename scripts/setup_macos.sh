#!/usr/bin/env bash
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"

BUILD_MODE="release"
RUN_TESTS=1

for arg in "$@"; do
  case "$arg" in
    --debug)
      BUILD_MODE="debug"
      ;;
    --release)
      BUILD_MODE="release"
      ;;
    --skip-tests)
      RUN_TESTS=0
      ;;
    -h|--help)
      cat <<'EOF'
Tessera — macOS Apple Silicon (M1–M4) Setup & Build Script

Usage:
  ./scripts/setup_macos.sh [--release | --debug] [--skip-tests]

Steps performed:
  1. Verifies Xcode Command Line Tools, Rust toolchain, and LunarG Vulkan SDK (MoltenVK).
  2. Exports VULKAN_SDK, DYLD_LIBRARY_PATH, VK_ICD_FILENAMES, and VK_LAYER_PATH.
  3. Compiles all 11 Slang shaders into shaders/compiled/*.spv.
  4. Runs cargo test --workspace and builds tessera_launcher + tessera_client.
  5. Marks Launch_Tessera.command executable for Finder double-click launch.
EOF
      exit 0
      ;;
    *)
      echo "[Tessera] Unknown option: $arg (use --help for usage)" >&2
      exit 1
      ;;
  esac
done

echo "================================================================"
echo "  TESSERA · DEVAND ENGINE — macOS Apple Silicon Setup"
echo "================================================================"

ARCH="$(uname -m)"
OS_VER="$(sw_vers -productVersion 2>/dev/null || echo unknown)"
echo "[1/5] Host: macOS ${OS_VER} (${ARCH})"
if [[ "$ARCH" != "arm64" ]]; then
  echo "      Note: non-arm64 macOS host detected; MoltenVK path still applies."
fi

if ! xcode-select -p >/dev/null 2>&1; then
  echo "[Error] Xcode Command Line Tools are not installed." >&2
  echo "        Run: xcode-select --install" >&2
  exit 1
fi

if [[ -f "$HOME/.cargo/env" ]]; then
  # shellcheck disable=SC1091
  source "$HOME/.cargo/env"
fi

if ! command -v cargo >/dev/null 2>&1 || ! command -v rustc >/dev/null 2>&1; then
  echo "[Error] Rust (cargo/rustc) was not found." >&2
  echo "        Install with:" >&2
  echo "        curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh" >&2
  exit 1
fi
echo "      Rust: $(rustc --version)"

detect_vulkan_sdk() {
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
    if [[ -f "$prefix/lib/libvulkan.1.dylib" || -f "$prefix/share/vulkan/icd.d/MoltenVK_icd.json" ]]; then
      echo "$prefix"
      return 0
    fi
  done

  return 1
}

echo "[2/5] Detecting LunarG Vulkan SDK / MoltenVK..."
SDK_ROOT="$(detect_vulkan_sdk || true)"
if [[ -z "$SDK_ROOT" ]]; then
  echo "[Error] LunarG Vulkan SDK for macOS (MoltenVK) not found." >&2
  echo "        1. Download the macOS Vulkan SDK (1.3.280+ / 1.4+) from:" >&2
  echo "           https://vulkan.lunarg.com/sdk/home#mac" >&2
  echo "        2. Run the installer (include MoltenVK + System Global Components / Slang)." >&2
  echo "        3. Re-run: ./scripts/setup_macos.sh" >&2
  exit 1
fi

export VULKAN_SDK="$SDK_ROOT"
if [[ -d "$VULKAN_SDK/lib" ]]; then
  export DYLD_LIBRARY_PATH="$VULKAN_SDK/lib${DYLD_LIBRARY_PATH:+:$DYLD_LIBRARY_PATH}"
fi
if [[ -z "${VK_ICD_FILENAMES:-}" && -f "$VULKAN_SDK/share/vulkan/icd.d/MoltenVK_icd.json" ]]; then
  export VK_ICD_FILENAMES="$VULKAN_SDK/share/vulkan/icd.d/MoltenVK_icd.json"
fi
if [[ -z "${VK_LAYER_PATH:-}" && -d "$VULKAN_SDK/share/vulkan/explicit_layer.d" ]]; then
  export VK_LAYER_PATH="$VULKAN_SDK/share/vulkan/explicit_layer.d"
fi
echo "      VULKAN_SDK=${VULKAN_SDK}"
echo "      VK_ICD_FILENAMES=${VK_ICD_FILENAMES:-<default>}"

find_slangc() {
  for candidate in \
    "$ROOT/tools/slang/bin/slangc" \
    "$VULKAN_SDK/bin/slangc" \
    "/usr/local/bin/slangc" \
    "/opt/homebrew/bin/slangc"; do
    if [[ -x "$candidate" ]]; then
      echo "$candidate"
      return 0
    fi
  done
  if command -v slangc >/dev/null 2>&1; then
    command -v slangc
    return 0
  fi
  return 1
}

SHADERS=(avatar bloom clouds egui line particles post shadow sky voxel water)
mkdir -p "$ROOT/shaders/compiled"

echo "[3/5] Compiling 11 Slang shaders to SPIR-V 1.5..."
SLANGC="$(find_slangc || true)"
if [[ -n "$SLANGC" ]]; then
  echo "      Compiler: $SLANGC"
  for name in "${SHADERS[@]}"; do
    "$SLANGC" "$ROOT/shaders/${name}.slang" \
      -I "$ROOT/shaders" \
      -target spirv \
      -profile spirv_1_5 \
      -matrix-layout-column-major \
      -fvk-use-entrypoint-name \
      -O2 \
      -o "$ROOT/shaders/compiled/${name}.spv"
  done
  echo "      All 11 shaders compiled cleanly into shaders/compiled/*.spv."
else
  missing=0
  for name in "${SHADERS[@]}"; do
    if [[ ! -f "$ROOT/shaders/compiled/${name}.spv" ]]; then
      missing=1
    fi
  done
  if [[ "$missing" -eq 0 ]]; then
    echo "      Warning: slangc not found, using existing precompiled shaders/compiled/*.spv."
  else
    echo "[Error] slangc not found and shaders/compiled/*.spv is incomplete." >&2
    echo "        Install LunarG Vulkan SDK 1.4+ with Slang or place slangc in tools/slang/bin/slangc." >&2
    exit 1
  fi
fi

if [[ "$RUN_TESTS" -eq 1 ]]; then
  echo "[4/5] Running workspace unit tests..."
  cargo test --workspace
else
  echo "[4/5] Skipping tests (--skip-tests)."
fi

echo "[5/5] Building Tessera workspace (${BUILD_MODE})..."
if [[ "$BUILD_MODE" == "release" ]]; then
  cargo build --workspace --release
else
  cargo build --workspace
fi

chmod +x "$ROOT/Launch_Tessera.command" "$ROOT/scripts/setup_macos.sh"

echo ""
echo "================================================================"
echo "  Tessera is ready on macOS Apple Silicon!"
echo "  Launch from Finder:   double-click Launch_Tessera.command"
echo "  Launch from Terminal: ./Launch_Tessera.command"
echo "================================================================"
