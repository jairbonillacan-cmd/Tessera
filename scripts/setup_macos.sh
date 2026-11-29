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
Tessera — macOS Apple Silicon (M1–M4) Self-Contained Setup & Build Script

Usage:
  ./scripts/setup_macos.sh [--release | --debug] [--skip-tests]

Steps performed (all tools installed strictly inside ./tools/):
  1. Verifies Xcode Command Line Tools and bootstraps Rust (+ rustfmt, clippy, rust-src, rust-analyzer) into tools/{rustup,cargo}.
  2. Verifies or downloads portable Vulkan 1.4 / MoltenVK + validation layers into tools/vulkan/.
  3. Verifies or downloads portable Slang compiler into tools/slang/ and compiles all 11 shaders.
  4. Runs cargo test --workspace and builds tessera_launcher + tessera_client.
  5. Builds Tessera.app and marks Launch_Tessera.command and dev_env.sh executable.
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
echo "  TESSERA · DEVAND ENGINE — Self-Contained macOS Setup"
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

mkdir -p "$ROOT/tools"

# Bootstrap self-contained Rust toolchain strictly inside tools/{rustup,cargo}
if [[ ! -x "$ROOT/tools/cargo/bin/cargo" ]]; then
  echo "      Installing self-contained Rust toolchain into tools/{rustup,cargo}..."
  RUSTUP_HOME="$ROOT/tools/rustup" CARGO_HOME="$ROOT/tools/cargo" \
    sh -c 'curl --proto "=https" --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y --no-modify-path --default-toolchain stable --component rustfmt,clippy,rust-src,rust-analyzer'
fi

# Bootstrap portable Slang compiler into tools/slang if missing
if [[ ! -x "$ROOT/tools/slang/bin/slangc" ]]; then
  echo "      Downloading portable Slang compiler into tools/slang..."
  SLANG_TMP="$ROOT/tools/.tmp_slang"
  rm -rf "$SLANG_TMP" "$ROOT/tools/slang"
  mkdir -p "$SLANG_TMP" "$ROOT/tools/slang"
  SLANG_URL="$(curl -fsSL https://api.github.com/repos/shader-slang/slang/releases/latest | python3 -c 'import sys,json; r=json.load(sys.stdin); print(next(a["browser_download_url"] for a in r["assets"] if "macos-aarch64" in a["name"] and a["name"].endswith(".zip")))')"
  curl -fL "$SLANG_URL" -o "$SLANG_TMP/slang.zip"
  unzip -q "$SLANG_TMP/slang.zip" -d "$ROOT/tools/slang"
  rm -rf "$SLANG_TMP"
fi

# Bootstrap portable Vulkan 1.4 / MoltenVK into tools/vulkan if missing
echo "[2/5] Checking portable Vulkan 1.4 / MoltenVK SDK..."
if [[ ! -f "$ROOT/tools/vulkan/lib/libvulkan.1.dylib" || ! -f "$ROOT/tools/vulkan/lib/libMoltenVK.dylib" ]]; then
  if command -v brew >/dev/null 2>&1; then
    echo "      Downloading portable Vulkan bottles into tools/vulkan..."
    rm -rf "$ROOT/tools/.tmp_bottles" "$ROOT/tools/.tmp_stage"
    mkdir -p "$ROOT/tools/.tmp_bottles" "$ROOT/tools/.tmp_stage" "$ROOT/tools/vulkan"/{bin,lib,include,share,etc/vulkan/icd.d,share/vulkan/icd.d,share/vulkan/explicit_layer.d}
    HOMEBREW_CACHE="$ROOT/tools/.tmp_bottles" \
      brew fetch --force-bottle --deps \
        molten-vk vulkan-loader vulkan-headers vulkan-validationlayers vulkan-tools spirv-tools glslang
    ROOT="$ROOT" python3 - <<'PY'
import json, os, pathlib, shutil, subprocess, tarfile

root = pathlib.Path(os.environ["ROOT"])
bottles_dir = root / "tools" / ".tmp_bottles" / "downloads"
stage_dir = root / "tools" / ".tmp_stage"
vk_dir = root / "tools" / "vulkan"

for tb in sorted(bottles_dir.glob("*.tar.gz")):
    with tarfile.open(tb, "r:gz") as tf:
        tf.extractall(stage_dir, filter="tar")

def merge_tree(src: pathlib.Path, dst: pathlib.Path):
    dst.mkdir(parents=True, exist_ok=True)
    for item in src.iterdir():
        target = dst / item.name
        if item.is_symlink():
            if target.exists() or target.is_symlink():
                target.unlink()
            os.symlink(os.readlink(item), target)
        elif item.is_dir():
            merge_tree(item, target)
        else:
            if target.exists() or target.is_symlink():
                target.unlink()
            shutil.copy2(item, target)

for formula_dir in sorted(stage_dir.iterdir()):
    if not formula_dir.is_dir():
        continue
    for ver_dir in sorted(formula_dir.iterdir()):
        if not ver_dir.is_dir():
            continue
        for sub in ("bin", "lib", "include", "share"):
            s = ver_dir / sub
            if s.is_dir():
                merge_tree(s, vk_dir / sub)

for dirpath, _, filenames in os.walk(vk_dir):
    for fn in filenames:
        p = pathlib.Path(dirpath) / fn
        if not p.is_symlink():
            os.chmod(p, p.stat().st_mode | 0o200)

icd_doc = {
    "file_format_version": "1.0.0",
    "ICD": {
        "library_path": "../../../lib/libMoltenVK.dylib",
        "api_version": "1.4.0",
        "is_portability_driver": True,
    },
}
for rel in ("share/vulkan/icd.d/MoltenVK_icd.json", "etc/vulkan/icd.d/MoltenVK_icd.json"):
    out_p = vk_dir / rel
    out_p.parent.mkdir(parents=True, exist_ok=True)
    out_p.write_text(json.dumps(icd_doc, indent=4) + "\n", encoding="utf-8")

val_json = vk_dir / "share/vulkan/explicit_layer.d/VkLayer_khronos_validation.json"
if val_json.is_file():
    vdata = json.loads(val_json.read_text(encoding="utf-8"))
    vdata["layer"]["library_path"] = "../../../lib/libVkLayer_khronos_validation.dylib"
    val_json.write_text(json.dumps(vdata, indent=4) + "\n", encoding="utf-8")

MACHO_MAGICS = {
    b"\xfe\xed\xfa\xce", b"\xce\xfa\xed\xfe",
    b"\xfe\xed\xfa\xcf", b"\xcf\xfa\xed\xfe",
    b"\xca\xfe\xba\xbe", b"\xbe\xba\xfe\xca",
}
def is_macho(p: pathlib.Path) -> bool:
    if p.is_symlink() or not p.is_file():
        return False
    with p.open("rb") as f:
        return f.read(4) in MACHO_MAGICS

def get_rpaths(p: pathlib.Path):
    out = subprocess.check_output(["otool", "-l", str(p)], text=True)
    lines = out.splitlines()
    rpaths = []
    for i, line in enumerate(lines):
        if "cmd LC_RPATH" in line:
            for j in range(i + 1, min(i + 6, len(lines))):
                s = lines[j].strip()
                if s.startswith("path "):
                    rpaths.append(s.split("path ", 1)[1].split(" (offset", 1)[0].strip())
                    break
    return rpaths

def get_deps(p: pathlib.Path):
    out = subprocess.check_output(["otool", "-L", str(p)], text=True)
    lines = [l.strip() for l in out.splitlines()[1:] if l.strip()]
    return [l.split(" (compatibility version", 1)[0].strip() for l in lines]

def relocate_macho(p: pathlib.Path, is_dylib: bool):
    if is_dylib:
        subprocess.check_call(["install_name_tool", "-id", f"@rpath/{p.name}", str(p)])
    desired_rpath = "@loader_path" if is_dylib else "@loader_path/../lib"
    for rp in get_rpaths(p):
        if "@@HOMEBREW" in rp or "/opt/homebrew" in rp or "/usr/local" in rp:
            subprocess.check_call(["install_name_tool", "-delete_rpath", rp, str(p)])
    if desired_rpath not in get_rpaths(p):
        subprocess.check_call(["install_name_tool", "-add_rpath", desired_rpath, str(p)])
    for dep in get_deps(p):
        if dep.startswith("@@HOMEBREW") or dep.startswith("/opt/homebrew") or dep.startswith("/usr/local"):
            base = os.path.basename(dep)
            new_dep = f"@loader_path/{base}" if is_dylib else f"@loader_path/../lib/{base}"
            subprocess.check_call(["install_name_tool", "-change", dep, new_dep, str(p)])
    subprocess.check_call(["codesign", "--force", "--sign", "-", str(p)], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)

for p in sorted((vk_dir / "lib").glob("*.dylib")):
    if is_macho(p):
        relocate_macho(p, is_dylib=True)
for p in sorted((vk_dir / "bin").iterdir()):
    if is_macho(p):
        relocate_macho(p, is_dylib=False)
PY
    rm -rf "$ROOT/tools/.tmp_bottles" "$ROOT/tools/.tmp_stage"
  fi
fi

# Activate self-contained workspace environment
# shellcheck disable=SC1091
source "$ROOT/dev_env.sh"

echo "      Rust:       $(rustc --version)"
echo "      VULKAN_SDK: ${VULKAN_SDK}"
echo "      ICD:        ${VK_ICD_FILENAMES:-<default>}"

echo "[3/5] Compiling 11 Slang shaders to SPIR-V 1.5..."
"$ROOT/scripts/compile_shaders.sh"

if [[ "$RUN_TESTS" -eq 1 ]]; then
  echo "[4/5] Running workspace unit tests..."
  cargo test --workspace
else
  echo "[4/5] Skipping tests (--skip-tests)."
fi

echo "[5/5] Building Tessera workspace (${BUILD_MODE}) and Tessera.app..."
if [[ "$BUILD_MODE" == "release" ]]; then
  cargo build --workspace --release
else
  cargo build --workspace
fi

"$ROOT/scripts/create_macos_app.sh"
chmod +x "$ROOT/dev_env.sh" "$ROOT/Launch_Tessera.command" "$ROOT/scripts/setup_macos.sh" "$ROOT/scripts/compile_shaders.sh" "$ROOT/scripts/create_macos_app.sh"

echo ""
echo "================================================================"
echo "  Tessera self-contained macOS environment is ready!"
echo "  Develop in Terminal:  source ./dev_env.sh   (or ./dev_env.sh cargo ...)"
echo "  Compile shaders:      ./scripts/compile_shaders.sh"
echo "  Launch app:           open ./Tessera.app    (or ./Launch_Tessera.command)"
echo "================================================================"
