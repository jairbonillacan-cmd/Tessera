#!/usr/bin/env bash
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
APP_DIR="$ROOT/Tessera.app"
CONTENTS="$APP_DIR/Contents"
MACOS_DIR="$CONTENTS/MacOS"
RESOURCES="$CONTENTS/Resources"
ICON_SRC="$ROOT/assets/brand/supervivencia-v2/logos/icono-tessera.png"
if [[ ! -f "$ICON_SRC" ]]; then
  ICON_SRC="$ROOT/assets/brand/tessera-icono.png"
fi

echo "[Devand] Building native macOS app bundle: $APP_DIR"

rm -rf "$APP_DIR"
mkdir -p "$MACOS_DIR" "$RESOURCES"

# 1. Generate native macOS .icns icon from the official Tessera v2 PNG
if [[ -f "$ICON_SRC" ]] && command -v sips >/dev/null 2>&1 && command -v iconutil >/dev/null 2>&1; then
  TMP_ICONSET="$(mktemp -d)/Tessera.iconset"
  mkdir -p "$TMP_ICONSET"
  for size in 16 32 128 256 512; do
    sips -z "$size" "$size" "$ICON_SRC" --out "$TMP_ICONSET/icon_${size}x${size}.png" >/dev/null
    size2x=$((size * 2))
    sips -z "$size2x" "$size2x" "$ICON_SRC" --out "$TMP_ICONSET/icon_${size}x${size}@2x.png" >/dev/null
  done
  iconutil -c icns "$TMP_ICONSET" -o "$RESOURCES/Tessera.icns"
  rm -rf "$(dirname "$TMP_ICONSET")"
fi

VERSION_STR="$(sed -nE 's/.*ENGINE_VERSION[^=]*=[[:space:]]*"([^"]+)".*/\1/p' "$ROOT/crates/devand_core/src/lib.rs" | head -n1)"
VERSION_STR="${VERSION_STR:-0.1.0}"
BUNDLE_VER="${VERSION_STR%%-*}"

# 2. Write Info.plist with Retina HiDPI support
cat > "$CONTENTS/Info.plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleName</key>
    <string>Tessera</string>
    <key>CFBundleDisplayName</key>
    <string>Tessera</string>
    <key>CFBundleIdentifier</key>
    <string>net.devand.tessera</string>
    <key>CFBundleVersion</key>
    <string>${BUNDLE_VER}</string>
    <key>CFBundleShortVersionString</key>
    <string>${VERSION_STR}</string>
    <key>CFBundlePackageType</key>
    <string>APPL</string>
    <key>CFBundleExecutable</key>
    <string>Tessera</string>
    <key>CFBundleIconFile</key>
    <string>Tessera</string>
    <key>LSMinimumSystemVersion</key>
    <string>13.0</string>
    <key>NSHighResolutionCapable</key>
    <true/>
    <key>NSSupportsAutomaticGraphicsSwitching</key>
    <false/>
</dict>
</plist>
EOF

# 3. Compile tiny native Mach-O launcher stub (zero Terminal window, native Dock icon & menu bar)
TMP_SRC="$(mktemp -d)/tessera_app_stub.c"
cat > "$TMP_SRC" <<'CEOF'
#include <dirent.h>
#include <libgen.h>
#include <limits.h>
#include <mach-o/dyld.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/stat.h>
#include <unistd.h>

static int is_file(const char *path) {
    struct stat st;
    return path && stat(path, &st) == 0 && S_ISREG(st.st_mode);
}

static int is_exec(const char *path) {
    return is_file(path) && access(path, X_OK) == 0;
}

static int is_dir(const char *path) {
    struct stat st;
    return path && stat(path, &st) == 0 && S_ISDIR(st.st_mode);
}

static int has_workspace_markers(const char *dir) {
    char p1[PATH_MAX], p2[PATH_MAX];
    snprintf(p1, sizeof(p1), "%s/shaders", dir);
    snprintf(p2, sizeof(p2), "%s/assets", dir);
    return is_dir(p1) && is_dir(p2);
}

static int detect_vulkan_sdk(const char *root_dir, char *out, size_t out_len) {
    if (root_dir && root_dir[0] != '\0') {
        char local[PATH_MAX], libp[PATH_MAX], icd1[PATH_MAX], icd2[PATH_MAX];
        snprintf(local, sizeof(local), "%s/tools/vulkan", root_dir);
        snprintf(libp, sizeof(libp), "%s/lib/libvulkan.1.dylib", local);
        snprintf(icd1, sizeof(icd1), "%s/share/vulkan/icd.d/MoltenVK_icd.json", local);
        snprintf(icd2, sizeof(icd2), "%s/etc/vulkan/icd.d/MoltenVK_icd.json", local);
        if (is_dir(local) && (is_file(libp) || is_file(icd1) || is_file(icd2))) {
            snprintf(out, out_len, "%s", local);
            return 1;
        }
    }

    const char *env_sdk = getenv("VULKAN_SDK");
    if (env_sdk && env_sdk[0] != '\0' && is_dir(env_sdk)) {
        snprintf(out, out_len, "%s", env_sdk);
        return 1;
    }

    const char *home = getenv("HOME");
    if (home && home[0] != '\0') {
        char sdk_parent[PATH_MAX];
        snprintf(sdk_parent, sizeof(sdk_parent), "%s/VulkanSDK", home);
        DIR *d = opendir(sdk_parent);
        if (d) {
            char best[PATH_MAX] = "";
            struct dirent *ent;
            while ((ent = readdir(d)) != NULL) {
                if (ent->d_name[0] == '.') continue;
                char candidate[PATH_MAX], libp[PATH_MAX], icdp[PATH_MAX];
                snprintf(candidate, sizeof(candidate), "%s/%s/macOS", sdk_parent, ent->d_name);
                snprintf(libp, sizeof(libp), "%s/lib/libvulkan.1.dylib", candidate);
                snprintf(icdp, sizeof(icdp), "%s/share/vulkan/icd.d/MoltenVK_icd.json", candidate);
                if (is_dir(candidate) && (is_file(libp) || is_file(icdp))) {
                    if (strcmp(candidate, best) > 0) {
                        snprintf(best, sizeof(best), "%s", candidate);
                    }
                }
            }
            closedir(d);
            if (best[0] != '\0') {
                snprintf(out, out_len, "%s", best);
                return 1;
            }
        }
    }

    const char *prefixes[] = { "/opt/homebrew", "/usr/local" };
    for (size_t i = 0; i < 2; i++) {
        char libp[PATH_MAX], icd1[PATH_MAX], icd2[PATH_MAX];
        snprintf(libp, sizeof(libp), "%s/lib/libvulkan.1.dylib", prefixes[i]);
        snprintf(icd1, sizeof(icd1), "%s/share/vulkan/icd.d/MoltenVK_icd.json", prefixes[i]);
        snprintf(icd2, sizeof(icd2), "%s/etc/vulkan/icd.d/MoltenVK_icd.json", prefixes[i]);
        if (is_file(libp) || is_file(icd1) || is_file(icd2)) {
            snprintf(out, out_len, "%s", prefixes[i]);
            return 1;
        }
    }
    return 0;
}

static void show_alert(const char *msg) {
    char cmd[2048];
    snprintf(cmd, sizeof(cmd),
             "/usr/bin/osascript -e 'display alert \"Tessera\" message \"%s\" as critical'",
             msg);
    (void)system(cmd);
}

int main(int argc, char **argv) {
    (void)argc;
    (void)argv;

    char exe_raw[PATH_MAX];
    uint32_t sz = sizeof(exe_raw);
    char root_dir[PATH_MAX] = "";

    if (_NSGetExecutablePath(exe_raw, &sz) == 0) {
        char exe_real[PATH_MAX];
        if (realpath(exe_raw, exe_real) != NULL) {
            // Tessera.app/Contents/MacOS/Tessera -> parent of Tessera.app
            char tmp[PATH_MAX];
            snprintf(tmp, sizeof(tmp), "%s", exe_real);
            char *d1 = dirname(tmp);            // .../Tessera.app/Contents/MacOS
            char t1[PATH_MAX]; snprintf(t1, sizeof(t1), "%s", d1);
            char *d2 = dirname(t1);             // .../Tessera.app/Contents
            char t2[PATH_MAX]; snprintf(t2, sizeof(t2), "%s", d2);
            char *d3 = dirname(t2);             // .../Tessera.app
            char t3[PATH_MAX]; snprintf(t3, sizeof(t3), "%s", d3);
            char *d4 = dirname(t3);             // workspace root
            if (has_workspace_markers(d4)) {
                snprintf(root_dir, sizeof(root_dir), "%s", d4);
            }
        }
    }

    if (root_dir[0] == '\0' && has_workspace_markers(TESSERA_FALLBACK_ROOT)) {
        snprintf(root_dir, sizeof(root_dir), "%s", TESSERA_FALLBACK_ROOT);
    }

    if (root_dir[0] == '\0') {
        show_alert("No se encontro la carpeta del proyecto Tessera (assets/ y shaders/). Mueve Tessera.app junto a la carpeta del proyecto.");
        return 1;
    }

    (void)chdir(root_dir);

    // Configure self-contained workspace tools/ first (Rust, Slang, Vulkan)
    char rustup_dir[PATH_MAX], cargo_dir[PATH_MAX];
    snprintf(rustup_dir, sizeof(rustup_dir), "%s/tools/rustup", root_dir);
    snprintf(cargo_dir, sizeof(cargo_dir), "%s/tools/cargo", root_dir);
    if (is_dir(rustup_dir)) {
        setenv("RUSTUP_HOME", rustup_dir, 1);
    }
    if (is_dir(cargo_dir)) {
        setenv("CARGO_HOME", cargo_dir, 1);
    }

    const char *home = getenv("HOME");
    const char *old_path = getenv("PATH");
    char new_path[8192];
    snprintf(new_path, sizeof(new_path),
             "%s/tools/cargo/bin:%s/tools/slang/bin:%s/tools/vulkan/bin:%s/.cargo/bin:/opt/homebrew/bin:/usr/local/bin:%s",
             root_dir, root_dir, root_dir,
             home ? home : "", old_path ? old_path : "/usr/bin:/bin");
    setenv("PATH", new_path, 1);

    // Configure Vulkan / MoltenVK environment (prefer workspace tools/vulkan)
    char sdk[PATH_MAX];
    if (detect_vulkan_sdk(root_dir, sdk, sizeof(sdk))) {
        setenv("VULKAN_SDK", sdk, 1);

        char lib_dir[PATH_MAX];
        snprintf(lib_dir, sizeof(lib_dir), "%s/lib", sdk);
        if (is_dir(lib_dir)) {
            const char *old_dyld = getenv("DYLD_FALLBACK_LIBRARY_PATH");
            char new_dyld[4096];
            if (old_dyld && old_dyld[0] != '\0') {
                snprintf(new_dyld, sizeof(new_dyld), "%s:%s", lib_dir, old_dyld);
            } else {
                snprintf(new_dyld, sizeof(new_dyld), "%s", lib_dir);
            }
            setenv("DYLD_FALLBACK_LIBRARY_PATH", new_dyld, 1);
        }

        char icd1[PATH_MAX], icd2[PATH_MAX];
        snprintf(icd1, sizeof(icd1), "%s/share/vulkan/icd.d/MoltenVK_icd.json", sdk);
        snprintf(icd2, sizeof(icd2), "%s/etc/vulkan/icd.d/MoltenVK_icd.json", sdk);
        const char *cands[] = {
            icd1,
            icd2,
            "/opt/homebrew/etc/vulkan/icd.d/MoltenVK_icd.json",
            "/opt/homebrew/share/vulkan/icd.d/MoltenVK_icd.json",
            "/usr/local/share/vulkan/icd.d/MoltenVK_icd.json",
            "/usr/local/etc/vulkan/icd.d/MoltenVK_icd.json"
        };
        for (size_t i = 0; i < 6; i++) {
            if (is_file(cands[i])) {
                setenv("VK_ICD_FILENAMES", cands[i], 1);
                break;
            }
        }

        char layer_dir[PATH_MAX];
        snprintf(layer_dir, sizeof(layer_dir), "%s/share/vulkan/explicit_layer.d", sdk);
        if (is_dir(layer_dir)) {
            setenv("VK_LAYER_PATH", layer_dir, 1);
        }
    }

    char launcher[PATH_MAX] = "";
    char rel[PATH_MAX], dbg[PATH_MAX];
    snprintf(rel, sizeof(rel), "%s/target/release/tessera_launcher", root_dir);
    snprintf(dbg, sizeof(dbg), "%s/target/debug/tessera_launcher", root_dir);

    if (is_exec(rel)) {
        snprintf(launcher, sizeof(launcher), "%s", rel);
    } else if (is_exec(dbg)) {
        snprintf(launcher, sizeof(launcher), "%s", dbg);
    } else {
        show_alert("No se encontro tessera_launcher compilado. Ejecuta ./scripts/setup_macos.sh en Terminal.");
        return 1;
    }

    char *exec_argv[] = { launcher, NULL };
    execv(launcher, exec_argv);

    show_alert("No se pudo iniciar tessera_launcher.");
    return 1;
}
CEOF

clang -O2 -Wall -Wextra \
  -DTESSERA_FALLBACK_ROOT="\"$ROOT\"" \
  -o "$MACOS_DIR/Tessera" \
  "$TMP_SRC"
rm -rf "$(dirname "$TMP_SRC")"

# 4. Ad-hoc sign bundle and register with LaunchServices / Finder
codesign --force --deep --sign - "$APP_DIR" >/dev/null 2>&1 || true
touch "$APP_DIR"

echo "[Devand] Created $APP_DIR successfully!"
