#!/usr/bin/env bash
# Tessera self-contained macOS development environment.
# Usage:
#   source ./dev_env.sh              # activate in current zsh/bash shell
#   ./dev_env.sh cargo test          # run a single command inside the local env

if [ -n "${ZSH_VERSION:-}" ]; then
  eval '_TESSERA_SCRIPT="${(%):-%x}"'
elif [ -n "${BASH_VERSION:-}" ]; then
  _TESSERA_SCRIPT="${BASH_SOURCE[0]}"
else
  _TESSERA_SCRIPT="$0"
fi

export TESSERA_ROOT="$(cd "$(dirname "$_TESSERA_SCRIPT")" && pwd)"
unset _TESSERA_SCRIPT

export RUSTUP_HOME="$TESSERA_ROOT/tools/rustup"
export CARGO_HOME="$TESSERA_ROOT/tools/cargo"
export VULKAN_SDK="$TESSERA_ROOT/tools/vulkan"

if [ -f "$VULKAN_SDK/share/vulkan/icd.d/MoltenVK_icd.json" ]; then
  export VK_ICD_FILENAMES="$VULKAN_SDK/share/vulkan/icd.d/MoltenVK_icd.json"
elif [ -f "$VULKAN_SDK/etc/vulkan/icd.d/MoltenVK_icd.json" ]; then
  export VK_ICD_FILENAMES="$VULKAN_SDK/etc/vulkan/icd.d/MoltenVK_icd.json"
fi

if [ -d "$VULKAN_SDK/share/vulkan/explicit_layer.d" ]; then
  export VK_LAYER_PATH="$VULKAN_SDK/share/vulkan/explicit_layer.d"
fi

# Always use DYLD_FALLBACK_LIBRARY_PATH (never DYLD_LIBRARY_PATH) on macOS
if [ -d "$VULKAN_SDK/lib" ]; then
  case ":${DYLD_FALLBACK_LIBRARY_PATH:-}:" in
    *":${VULKAN_SDK}/lib:"*) ;;
    *) export DYLD_FALLBACK_LIBRARY_PATH="$VULKAN_SDK/lib${DYLD_FALLBACK_LIBRARY_PATH:+:$DYLD_FALLBACK_LIBRARY_PATH}" ;;
  esac
fi

for _tessera_bin in "$VULKAN_SDK/bin" "$TESSERA_ROOT/tools/slang/bin" "$CARGO_HOME/bin"; do
  if [ -d "$_tessera_bin" ]; then
    case ":${PATH}:" in
      *":${_tessera_bin}:"*) ;;
      *) export PATH="${_tessera_bin}:${PATH}" ;;
    esac
  fi
done
unset _tessera_bin

_TESSERA_SOURCED=0
if [ -n "${ZSH_VERSION:-}" ]; then
  case "${ZSH_EVAL_CONTEXT:-}" in
    *:file*) _TESSERA_SOURCED=1 ;;
  esac
elif [ -n "${BASH_VERSION:-}" ]; then
  if [ "${BASH_SOURCE[0]}" != "$0" ]; then
    _TESSERA_SOURCED=1
  fi
fi

if [ "$_TESSERA_SOURCED" -eq 0 ]; then
  unset _TESSERA_SOURCED
  if [ "$#" -gt 0 ]; then
    exec "$@"
  else
    echo "Tessera local dev environment ($TESSERA_ROOT/tools):"
    echo "  Activate in current shell:  source ./dev_env.sh"
    echo "  Run a one-off command:      ./dev_env.sh cargo check --workspace"
    echo "                              ./dev_env.sh cargo test --workspace"
    echo "                              ./dev_env.sh vulkaninfo --summary"
    echo "                              ./scripts/compile_shaders.sh"
  fi
else
  unset _TESSERA_SOURCED
fi
