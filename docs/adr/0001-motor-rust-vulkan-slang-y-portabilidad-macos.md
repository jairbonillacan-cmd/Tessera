# ADR-0001: Motor Rust + Vulkan 1.3/1.4 + Slang y Portabilidad macOS Apple Silicon

- **Estado**: Aceptado
- **Fecha**: 2026-11-28
- **Crates / Módulos afectados**: `crates/devand_rhi`, `crates/devand_render`, `shaders/`, `crates/tessera_launcher/src/main.rs`, `scripts/setup_macos.sh`, `Launch_Tessera.command`, `.github/workflows/ci.yml`

## Contexto

Tessera requiere un motor voxel moderno con presupuesto de fotogramas muy exigente: renderizado HDR de 16 bits (`R16G16B16A16_SFLOAT`) con 4× MSAA, mapas de sombras en cascada (`2048²`), iluminación atmosférica física, streaming continuo de chunks `32³` y edición interactiva sin micro-tirones.

Al mismo tiempo, el proyecto se desarrolla inicialmente sobre Windows (GPU AMD RX 9060 XT con Vulkan 1.4), pero necesita ejecutarse de forma nativa en **macOS Apple Silicon (M1–M4, `arm64`)** a través del LunarG Vulkan SDK y **MoltenVK**, además de validarse automáticamente en CI multiplataforma sin depender de un servidor con GPU dedicada.

Durante las primeras iteraciones (`v0.1.0-alpha`–`v0.2.0-alpha`) se detectaron dos cuellos de botella críticos que condicionaron la arquitectura RHI:
1. Llamadas puntuales a `vkDeviceWaitIdle()` al subir/descargar mallas de chunks, reconstruir flora o recentrar nubes detenían toda la tubería GPU y generaban tirones perceptibles.
2. En macOS, las apps abiertas desde Finder no heredan `DYLD_LIBRARY_PATH` ni `VK_ICD_FILENAMES`, y MoltenVK expone `VK_KHR_portability_enumeration` / `VK_KHR_portability_subset`, además de variaciones en *timestamp queries*, `composite_alpha` y extensiones opcionales de Vulkan 1.2/1.3.

## Decisión

1. **Stack nativo Rust + `ash` + `gpu-allocator` + Vulkan 1.3/1.4**:
   - Se utiliza Vulkan explícito mediante `ash` (`crates/devand_rhi`) con **Dynamic Rendering** (`VK_KHR_dynamic_rendering` / Vulkan 1.3) y **Synchronization2**, evitando la sobrecarga de gestionar objetos `VkRenderPass` / `VkFramebuffer` combinatorios.
   - La gestión de memoria GPU se delega en `gpu-allocator` con reservas dedicadas para buffers de vértices/índices, texturas HDR y mapas de sombras.
2. **Eliminación total de `vkDeviceWaitIdle()` en ejecución (`crates/devand_render/src/renderer.rs`)**:
   - Se reemplazan todas las esperas bloqueantes por una **cola diferida de destrucción de buffers/mallas** (`deferred_destroy_meshes: Vec<(u64, GpuMesh)>`) acoplada al número de serie monotónico de cada slot `FrameSync`.
   - Los recursos obsoletos solo se liberan tras completar `wait_for_fences(&[fence])` al inicio del frame correspondiente, y se vacían de forma determinista en `clear_chunks()` y `shutdown()`.
3. **Shaders en Slang compilados a SPIR-V 1.5 (`shaders/*.slang` → `shaders/compiled/*.spv`)**:
   - Los 11 shaders (`avatar`, `bloom`, `clouds`, `egui`, `line`, `particles`, `post`, `shadow`, `sky`, `voxel`, `water`) comparten utilidades en `shaders/common.slang` y se compilan con `slangc` (`-target spirv -profile spirv_1_5 -matrix-layout-column-major -fvk-use-entrypoint-name -O2`).
   - Los `.spv` precompilados permiten arranque instantáneo; `crates/devand_rhi/src/shader.rs` recompila automáticamente si cambia el `.slang` o `common.slang`, descubriendo `slangc`/`slangc.exe` en `tools/slang/bin/`, `$VULKAN_SDK/{Bin,bin}`, `~/VulkanSDK/*/macOS/bin`, `C:\VulkanSDK\*\Bin`, `/usr/local/bin`, `/opt/homebrew/bin` y `PATH`.
4. **Portabilidad de primera clase para macOS Apple Silicon / MoltenVK**:
   - `crates/devand_rhi/src/context.rs` resuelve `libvulkan.1.dylib` dinámicamente (`Entry::load()` con respaldo a `$VULKAN_SDK/lib`, `~/VulkanSDK/*/macOS/lib`, `/usr/local/lib`, `/opt/homebrew/lib`), habilita `VK_KHR_portability_enumeration` + `ENUMERATE_PORTABILITY_KHR` y `VK_KHR_portability_subset` cuando existen, consulta capacidades reales con `get_physical_device_features2` antes de activar cualquier característica opcional y protege las consultas de tiempo GPU mediante `supports_timestamps`.
   - `crates/devand_rhi/src/swapchain.rs` elige dinámicamente el conteo MSAA soportado (`4×` con respaldo `2×`/`1×`), `composite_alpha` válido y `PresentModeKHR` (`IMMEDIATE` → `MAILBOX` → `FIFO`).
   - `crates/tessera_launcher/src/main.rs` detecta automáticamente el LunarG Vulkan SDK en macOS e inyecta `VULKAN_SDK`, `DYLD_LIBRARY_PATH`, `VK_ICD_FILENAMES` (`MoltenVK_icd.json`) y `VK_LAYER_PATH` en el proceso hijo `tessera_client`.
   - Se incorporan `scripts/setup_macos.sh`, `Launch_Tessera.command` (ejecutable desde Finder, modo `100755`, LF puro) y el flujo de GitHub Actions `.github/workflows/ci.yml` con matriz `[windows-latest, macos-latest]` (`actions/checkout@v5`, `cargo check --workspace --all-targets` y `cargo test --workspace`).

## Alternativas consideradas

1. **`wgpu` como backend único de renderizado**:
   - *Ventajas*: abstracción directa sobre Metal, DX12 y Vulkan sin configurar MoltenVK.
   - *Motivo de descarte*: menor control fino sobre Dynamic Rendering, barreras Sync2, timestamps hardware y layouts exactos de buffers/mallas; el launcher ya emplea `iced`/`wgpu` donde encaja mejor, mientras el motor de juego se beneficia del control explícito de Vulkan (`ash`).
2. **GLSL / HLSL crudo en lugar de Slang**:
   - *Ventajas*: ecosistema maduro (`glslc`/`dxc`).
   - *Motivo de descarte*: Slang ofrece módulos compartidos más limpios (`common.slang`), tipado moderno y viene distribuido directamente dentro del LunarG Vulkan SDK tanto en Windows como en macOS.
3. **Destrucción sincrónica mediante `vkDeviceWaitIdle()`**:
   - *Ventajas*: implementación trivial de 1 línea.
   - *Motivo de descarte*: paraliza todos los *frames in flight* en cada rotura de bloque o desplazamiento de nubes, arruinando los percentiles 1 % Low.

## Consecuencias

- **Positivas**:
  - Ediciones de terreno, árboles y nubes sin bloqueos de tubería GPU (`0` llamadas a `device_wait_idle()` en bucle de juego).
  - Un único código fuente y un único conjunto de shaders Slang corren en Windows (Vulkan nativo) y macOS Apple Silicon (MoltenVK), validados en cada push en GitHub Actions (`windows-latest` + `macos-latest`).
  - Pruebas unitarias 100 % desacopladas de hardware GPU (`57+` tests ejecutables en runners headless).
- **Compromisos / Riesgos**:
  - En macOS el usuario debe instalar el LunarG Vulkan SDK (`1.3.280+` / `1.4+`) antes de la primera compilación; mitigado con `scripts/setup_macos.sh`, guía dedicada en `README.md` y mensajes de error explícitos.
  - Mantener la disciplina de consultar `get_physical_device_features2` y `supports_timestamps` al añadir nuevas funciones Vulkan para no romper MoltenVK.
