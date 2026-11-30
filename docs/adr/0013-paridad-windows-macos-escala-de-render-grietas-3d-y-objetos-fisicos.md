# ADR-0013: Paridad Integral Windows/macOS, Escala de Renderizado Desacoplada, Grietas 3D Voronoi y Objetos Físicos en el Suelo

- **Estado**: Aceptado *(complementa la portabilidad multiplataforma de ADR-0001 y evoluciona los sistemas de gameplay/UI de ADR-0008 y ADR-0010)*
- **Fecha**: 2026-11-29
- **Crates / Módulos afectados**: `crates/devand_rhi/src/{context,resources,swapchain}.rs`, `crates/devand_render/src/{avatar,chips,renderer,uniforms}.rs`, `crates/devand_audio/src/{lib,synth}.rs`, `crates/devand_core/src/{config,launch,lib}.rs`, `crates/tessera_sim/src/{flat_world,sim,lib}.rs`, `crates/tessera_client/src/{main,ui,keybind}.rs`, `crates/tessera_launcher/src/main.rs`, `shaders/{common,voxel,post,avatar,sky,water}.slang`, `dev_env.{ps1,bat,sh}`, `scripts/{setup_windows.ps1,compile_shaders.ps1,create_windows_app.ps1,create_macos_app.sh}`, `Launch Tessera.bat`

## Contexto

El desarrollo en Apple Silicon (`b2ca302`) incorporó mejoras sustanciales de rendimiento GPU/CPU, experiencia de usuario y jugabilidad (`render_scale` HDR desacoplado de la interfaz nativa, `FRAMES_IN_FLIGHT = 3`, subidas de buffers por lotes, rotura instantánea en `Freeplay`, fractura 3D Voronoi en `Story`, objetos físicos 3D `DroppedItem` con `Q`/`Ctrl+Q`, HUD `F3` de solo texto y entorno autocontenido en `tools/`), junto con su respectiva capa de integración nativa para macOS (`dev_env.sh`, `Tessera.app`).

Al trasladar e integrar este estado en **Windows**, era necesario resolver dos clases de brechas técnicas para garantizar **paridad completa Windows ↔ macOS**:

1. **Estabilidad y validación Vulkan 1.3/1.4 específica de Windows en GPUs discretas (AMD/NVIDIA/Intel)**:
   - Con `FRAMES_IN_FLIGHT = 3` y modos desbloqueados (`IMMEDIATE` / `MAILBOX`), compartir un único `render_finished` semaphore por slot de frame en vuelo (`FrameSync`) puede desencadenar colisiones `VUID-vkQueueSubmit-pSignalSemaphores-00067` cuando la cola de presentación aún no libera el semáforo de una imagen anterior; además, solicitar `>= 3` imágenes de swapchain con VSync desactivado evita bloqueos de adquisición.
   - `vk::ImageUsageFlags::TRANSIENT_ATTACHMENT` en las imágenes offscreen (`msaa_depth`, `msaa_hdr_color`) es beneficioso en arquitecturas TBDR (Apple Silicon / MoltenVK), pero en heaps discretos `GpuOnly` de Windows que realizan transiciones iniciales explícitas debe acotarse a `cfg!(target_os = "macos")`.
   - Faltaba un fallback robusto para `vulkan-1.dll`, detección de SDK/capas (`VK_LAYER_PATH`) sin sobrescribir `VK_ICD_FILENAMES` (preservando la selección por Registro de drivers hardware en Windows), y soporte directo para `C:\VoxRust\target`.
2. **Experiencia de escritorio nativa sin consola, touchpad de precisión y herramientas autocontenidas en Windows**:
   - Tanto `tessera_launcher.exe` como `tessera_client.exe` y `Launch Tessera.exe` abrían ventanas negras de consola (`PE Subsystem = 3`) o carecían de un flujo simétrico a `Tessera.app`, `dev_env.sh`, `compile_shaders.sh` y `setup_macos.sh`.
   - En portátiles Windows con **Precision Touchpad**, `winit` emite `MouseScrollDelta::LineDelta` fraccionales (< `0.25`), haciendo que la rueda discreta (`|y| > 0.1`) o bien ignorara gestos cortos o bien saltara múltiples ranuras de hotbar por gesto.

## Decisión

1. **Adaptaciones Vulkan 1.3/1.4 y RHI multiplataforma (`crates/devand_rhi`, `crates/devand_render`)**:
   - **Semáforos `render_finished` indexados por imagen de swapchain**: `Swapchain` gestiona `pub render_finished: Vec<vk::Semaphore>` (uno por cada imagen del swapchain) y solicita `caps.min_image_count.saturating_add(1).max(3)` cuando `!vsync`; `TesseraRenderer` adquiere `let render_done = self.swapchain.render_finished[image_index];` tras `acquire_next_image` y destruye los semáforos junto con el swapchain.
   - **Uso condicional de `TRANSIENT_ATTACHMENT`**: en `GpuImage::new_depth_msaa` y `GpuImage::new_hdr_target`, `vk::ImageUsageFlags::TRANSIENT_ATTACHMENT` solo se añade cuando `cfg!(target_os = "macos")`.
   - **Cargador fallback `vulkan-1.dll` en Windows**: `load_windows_fallback_entry` explora ancestros hacia `tools/vulkan/{Bin,bin}/vulkan-1.dll` y luego `$VULKAN_SDK/{Bin,Lib}`, la última versión de `C:\VulkanSDK\<ver>\Bin` y `%SystemRoot%\System32\vulkan-1.dll`.
   - **Escala de renderizado HDR desacoplada (`render_scale`) y cargas por lotes (`new_device_local_batch`)**: la escena 3D HDR (`R16G16B16A16_SFLOAT`), profundidad, resolved HDR y cadena Bloom corren en `swapchain.scene_extent` (`0.45..=1.0`, ajustable en *Video Settings* y por preset), mientras que el postprocesado `post.slang` y la capa `egui` dibujan a resolución nativa 1:1. Mallas de chunks y props arbóreos suben a VRAM mediante una sola asignación staging por lote (`new_device_local_batch`).

2. **Paridad de cliente, launcher y herramientas nativas en Windows (`tessera_client`, `tessera_launcher`, `scripts/`, `dev_env.*`)**:
   - **Cero consolas y branding nativo `.ico`**: `tessera_client` y `tessera_launcher` usan `#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]` junto con `build.rs` + `.rc` (`embed-resource`) para incrustar `icono-tessera.ico`. En release en Windows, `tessera_client` invoca `AttachConsole(ATTACH_PARENT_PROCESS)` para conservar logs si se lanza desde PowerShell/Terminal sin abrir consola al ejecutarse desde Explorer o el Launcher (`CREATE_NO_WINDOW`).
   - **Entorno Vulkan local en Windows sin romper ICDs**: `tessera_client` (`ensure_windows_local_vulkan_env`) y `tessera_launcher` (`configure_windows_vulkan_env` + fallback `C:\VoxRust\target`) configuran `VULKAN_SDK`, `PATH` y `VK_LAYER_PATH` dando prioridad a `tools/vulkan`, nunca tocando `VK_ICD_FILENAMES`/`VK_DRIVER_FILES`.
   - **Acumulador de scroll fraccional (`consume_line_scroll`)**: unifica ruedas dentadas (`±1.0`) y touchpads de precisión Windows con inversión instantánea al cambiar de sentido, en paralelo con `consume_pixel_scroll` (`24 px/paso`) de macOS. En `DropItem` (`Q`/`Ctrl+Q`) se ignoran también combinaciones con `Alt` además de `Super`.
   - **Suite de scripts Windows simétrica a macOS**:
     - `dev_env.ps1` / `dev_env.bat`: equivalentes de `dev_env.sh`.
     - `scripts/compile_shaders.ps1`: equivalente de `scripts/compile_shaders.sh` (compila los 11 `.slang` a `shaders/compiled/*.spv` con `slangc.exe`).
     - `scripts/create_windows_app.ps1`: equivalente de `scripts/create_macos_app.sh`; compila el lanzador Win32 GUI nativo **`Launch Tessera.exe`** (`PE Subsystem = 2 WINDOWS_GUI`, cero consola, DPI-aware, selecciona el `tessera_launcher.exe` más reciente entre `%CARGO_TARGET_DIR%`, `.\target` y `C:\VoxRust\target`) y actualiza `Jugar Tessera.lnk`. `create_macos_app.sh` también lee ahora `ENGINE_VERSION` dinámicamente desde `crates/devand_core/src/lib.rs`.
     - `scripts/setup_windows.ps1`: equivalente de `scripts/setup_macos.sh` con soporte para entorno autocontenido en `tools/` y flags `--release | --debug | --skip-tests | --self-contained`.

3. **Sistemas de jugabilidad y renderizado integrados (`tessera_sim`, `devand_render`, `devand_audio`, `shaders/`)**:
   - **Rotura instantánea en `Freeplay` y fractura 3D Voronoi en `Story`**: en `Freeplay` los bloques rompen en un solo pulso (`0 ms`, sin ensuciar el suelo); en `Story` los bloques muestran grietas 3D Voronoi `32×32` de 10 etapas (`mining_box_min/max` en `FrameUniforms` y `voxel.slang`) con temblor de impacto (`mining_hit_pulse`) y 5 micro-chispas de impacto (`spawn_mining_hit_sparks`) por golpe.
   - **Objetos físicos 3D en el suelo (`DroppedItem`)**: `Story` lanza ítems 3D físicos al romper bloques y ambos modos permiten soltar `1` (`Q`) o hasta un stack (`Ctrl+Q`) con colisión AABB `0.28 m`, flotabilidad y deriva en agua, fusión de stacks cercanos (`<= 64`), atracción magnética y animación rápida hacia la cintura (`PICKUP_ZIP_SECS`), junto con síntesis Foley `ItemPickup` e `ItemDrop` (`devand_audio`).
   - **Telemetría `F3` minimalista y mundo plano uniforme**: overlay `F3` de solo texto sin paneles oscuros (`f3_debug_hud_renders_text_only_without_background_panels`) y terreno plano uniforme en `flat_world.rs` (`FLAT_SURFACE_Y = 16`, sin sobrecoste de geometría exterior).

## Alternativas consideradas

1. **Mantener un único script de lanzamiento `.bat` con ventana CMD y semáforos `render_finished` por frame**:
   - *Ventajas*: cero archivos de stub Win32 nuevos.
   - *Motivo de descarte*: el `.bat` siempre parpadea una ventana de consola y carece de identidad nativa de app como `Tessera.app`; además, reutilizar `render_finished` por frame en vuelo (`FRAMES_IN_FLIGHT = 3`) viola reglas de sincronización de Vulkan en drivers Windows con FPS desbloqueados.
2. **Embeber un segundo crate Rust binario exclusivo para el lanzador raíz en lugar de `csc.exe`**:
   - *Ventajas*: todo escrito en Rust.
   - *Motivo de descarte*: un ejecutable raíz generado por `csc.exe` (.NET Framework 4.x preinstalado en Windows, análogo directo al stub `clang` C de `create_macos_app.sh`) produce un binario autónomo de < 20 KB con DPI-awareness y cero dependencias del directorio `target/` si se reubica, sin añadir targets extra de compilación a cada `cargo build --workspace`.

## Consecuencias

- **Positivas**:
  - Paridad completa de compilación, shaders SPIR-V 1.5, renderizado Vulkan 1.3/1.4, jugabilidad y flujo de desarrollo/lanzamiento entre **Windows** y **macOS Apple Silicon**.
  - Menor latencia de frames en vuelo (`FRAMES_IN_FLIGHT = 3`) y cero bloqueos/advertencias de semáforos en modos `IMMEDIATE` / `MAILBOX`.
  - Cero ventanas negras de terminal al abrir `Launch Tessera.exe`, `tessera_launcher.exe` o `tessera_client.exe` desde el Explorador, manteniendo salida en terminal cuando se lanza por CLI.
- **Compromisos / Riesgos**:
  - Dado que `*.spv` está excluido en `.gitignore`, tras hacer `git pull` en una máquina nueva o actualizada debe ejecutarse `.\scripts\compile_shaders.ps1` (o dejar que `devand_rhi::shader` recompile automáticamente los cambios si `slangc.exe` está accesible).
  - La generación de `Launch Tessera.exe` asume un entorno Windows estándar con .NET Framework 4.x (`csc.exe` incluido en Windows 10/11).
