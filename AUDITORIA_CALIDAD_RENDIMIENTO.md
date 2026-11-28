# Tessera / Devand Engine — Auditoría de Calidad y Rendimiento

**Fecha:** 2026-11-27 · **Alcance:** todo el workspace (`crates/*`, `shaders/*`, configuración de build)
**Restricción respetada:** **no se ha modificado ni una línea de código fuente.** Este documento es un análisis + plan de mejora. Lo único creado es este archivo Markdown.

> ### Nota de estado del árbol
> La auditoría se realizó sobre el árbol tal como estaba al inicio de la sesión (commit `763d419`, working tree limpio). Las métricas de las secciones 1, 5 y 6 se midieron sobre ese estado: `cargo clippy` sin errores, `cargo test` con los 4 tests en verde.
>
> Durante la sesión (22:19:51–22:19:58) **otro proceso** modificó `devand_core/src/{config,lib,time}.rs`, `devand_physics/src/{aabb,lib}.rs` y `tessera_client/src/chat.rs`, y añadió `devand_core/src/keybindings.rs` y `tessera_client/src/inventory.rs`. Esos cambios **no** forman parte de esta auditoría y no se han tocado ni revertido. Aviso: en el instante de escribir esto `cargo check` falla porque `devand_physics/src/lib.rs` re-exporta `ControllerInput` e `is_point_in_water`, que aún no existen en `controller.rs`; es trabajo en curso, ajeno a este documento.
>
> Los hallazgos siguen siendo válidos porque se concentran en archivos que no se tocaron (`devand_render`, `devand_rhi`, `devand_voxel`, `tessera_sim`, `shaders/`, `ui.rs`, `main.rs`).

---

## 0. Resumen ejecutivo

El proyecto está **funcionalmente completo y compila limpio** (`cargo clippy --workspace --all-targets` → 0 errores; `cargo test --workspace` → 4 tests OK). El rendimiento, sin embargo, está dominado por un puñado de decisiones concretas y muy localizadas. Por orden de impacto:

| # | Hallazgo | Área | Impacto | Esfuerzo |
|---|---|---|---|---|
| 1 | **God rays**: 12 pasos × sombra de nubes analítica (3 capas × 5 taps × 2 ruidos) **por píxel** ⇒ ~1.400 `hash` por píxel, ~15–20k ALU/píxel | GPU | **Muy alto** | Bajo-Medio |
| 2 | `wait_idle()` + `immediate_submit()` **bloqueante por buffer** en cada subida de chunk (hasta 64 submits bloqueantes/frame) | RHI/CPU | **Muy alto** | Medio |
| 3 | Romper **una celda de árbol** re-malla **todo el bosque** (`rebuild_tree_geometry`), reconstruye el índice de raycast, clona colisionadores y re-sube la malla completa a GPU | Gameplay | **Alto** | Medio |
| 4 | Carga/guardado **zstd + I/O de disco en el hilo principal**, y escaneo de streaming a **60 Hz** (≈1000 lookups + sort + 600 iteraciones de descarga por tick) | CPU/IO | **Alto** | Medio |
| 5 | Mesher: **1 lookup HashMap + división entera por vóxel**; el campo de luz de cielo hace ~67.000 lecturas por chunk | CPU | **Alto** | Medio |
| 6 | El **panel de Mundos** hace `read_dir` + `read_to_string` + parse RON **de todos los mundos en cada frame** mientras está abierto (I/O de disco en el bucle de render) | CPU/IO | **Alto** | **Muy bajo** |
| 7 | Sin **LOD** ni oclusión; sombras (2×2048²) re-renderizadas cada frame; **PCF 16 taps × 2 cascadas**; MSAA 4× HDR a resolución nativa | GPU | Medio | Medio |
| 8 | Bucle: `ControlFlow::Poll` + `request_redraw()` siempre + limitador FPS con `sleep`+**spin**; se sigue renderizando **minimizado/ocluido** | CPU | Medio | Bajo |
| 9 | Calidad: **4 tests** en 15.7k líneas, **sin CI**, 78 warnings de clippy, **188 diffs de rustfmt**, 46 `unsafe` con **1** comentario `SAFETY` | Calidad | Medio | Bajo |
| 10 | **721 nodos** de dependencia, **14 crates duplicados** (glam 0.25/0.30, gpu-allocator 0.27/0.28…), **dos stacks gráficos** (ash + wgpu vía iced) | Build/QA | Medio | Medio |

**Si solo se hicieran 4 cosas:** (1) precomputar la sombra de nubes en una textura 2D y muestrearla a 1 tap, (2) god rays en un pase a media resolución, (3) eliminar `wait_idle`/`immediate_submit` por buffer con un staging ring + graveyard diferido, (4) cachear la lista de mundos en vez de leerla por frame.

---

## 1. Contexto y métricas del proyecto

| Métrica | Valor |
|---|---|
| Líneas Rust | **15.691** en **40** archivos |
| Shaders Slang | **12** archivos, **1.377** líneas |
| Crates del workspace | 8 (`devand_core`, `devand_voxel`, `devand_physics`, `devand_rhi`, `devand_render`, `tessera_sim`, `tessera_client`, `tessera_launcher`) |
| Nodos de dependencia resueltos | **721**; **14** nombres duplicados en distintas versiones |
| `cargo clippy --workspace --all-targets` | **0 errores**, **78 warnings distintos** (92 contando duplicados lib/test) |
| `cargo test --workspace` | **4 tests**, 0 fallos |
| `cargo fmt --check` | **188** diferencias (el código no está formateado con rustfmt) |
| `unsafe` | **46** sentencias `unsafe` (129 menciones de la palabra); **1** comentario `SAFETY` |
| `unwrap()` / `expect()` | 23 / 7 (la mayoría en inicialización) |
| `let _ =` (Result descartado) | **26** (17 en cliente/launcher) |
| `TODO`/`FIXME`/`HACK` | 0 |
| CI / `rust-toolchain.toml` / `rustfmt.toml` / `clippy.toml` / `deny.toml` `.editorconfig` | **no existen** |

Archivos más grandes (indicador de mantenibilidad):

| Archivo | Líneas | Nota |
|---|---|---|
| `crates/devand_render/src/renderer.rs` | **2.916** | `new()` = 522 líneas; `render_frame()` ≈ 1.030 líneas; 13 pipelines |
| `crates/tessera_client/src/ui.rs` | 1.259 | toda la UI en un archivo |
| `crates/tessera_launcher/src/main.rs` | 1.123 | iced + lógica de mundo en un archivo |
| `crates/devand_rhi/src/resources.rs` | 932 | 6 constructores de `GpuImage` casi idénticos |
| `crates/devand_voxel/src/flora.rs` | 782 | generación procedural + mallado de árboles |
| `crates/devand_voxel/src/mesher.rs` | 621 | greedy meshing + sky field + sub-vóxeles |

---

## 2. Rendimiento GPU (shaders) — el mayor coste actual

### 2.1 God rays: el problema número uno

`shaders/voxel.slang:291` llama a `evalGodRaysHDR` (definida en `voxel.slang:102`) **desde el fragment shader de todos los vóxeles opacos**. Con los valores por defecto (`god_rays_strength = 0.85`, `sun_elevation = 18.5` en `config/settings.ron`) el early-out **no se activa nunca**.

Dentro del bucle (`voxel.slang:120-141`, `STEPS = 12`), por **cada** uno de los 12 pasos:

```slang
float cloudVis = sampleRealCloudShadow(samplePos, sunDir, ...);  // voxel.slang:131
```

Y `sampleRealCloudShadow` (`shaders/common.slang:143`) evalúa **3 capas** × **5 taps** × `evalCloudLayerDensity2D`, y cada densidad son **2 `valueNoise2D`**, y cada `valueNoise2D` son **4 `hash21`**:

```
12 pasos × 3 capas × 5 taps × 2 ruidos = 360 valueNoise2D
360 × 4 hash21 ....................... = 1.440 hash21 por píxel
```

Además, **fuera** de los god rays, el mismo píxel paga:

| Coste | Ubicación | Aprox. |
|---|---|---|
| `sampleRealCloudShadow` para la luz directa | `voxel.slang:211` | +120 `hash21` |
| `applyInsideCloudFog` → `evalCloudDensity3D` (siempre se calcula `camD` antes del early-out) | `voxel.slang:304` → `common.slang:372-395` | ≥24 `hash21` (hasta ~170 si estás dentro) |
| `fbm2D`/`valueNoise2D` para modular el albedo | `voxel.slang:186-202` | ~24–36 `hash21` |
| PCF de sombra 16 taps × 2 cascadas en la banda de mezcla | `voxel.slang:89-98` + `common.slang:341-355` | 32 muestras de textura |
| `evalPhysicalSkyHDR` ×3 + `evalSunTransmittance` | `voxel.slang:246-257`, `300` | decenas de `pow`/`exp` |

Total estimado: **≥1.600 evaluaciones de hash por píxel** (≈15–20k operaciones ALU si contamos cada `hash21` con ~10 ops). A 1600×900 son **~1.4 M de píxeles** ⇒ del orden de **2·10¹⁰ operaciones por frame** solo en este shader. Esto no es "un poco caro": es el techo de rendimiento del juego y explica por qué hace falta una GPU grande para 1600×900.

**Recomendación (sin cambiar el look):**

1. **Precomputar la sombra de nubes en una textura 2D** una vez por frame (o cada 2–4 frames) en un pase GPU pequeño (p. ej. 512²/1024² cubriendo el área visible con la proyección del sol). Todos los consumidores (`voxel.slang`, `water.slang:78`, `avatar.slang:53`, `sky.slang:37`, `clouds.slang:59` y los propios god rays) pasan a **1 tap** en vez de 120 hashes. Ganancia esperada: **~1 orden de magnitud** en el fragment shader.
2. **God rays en un pase separado a 1/2 o 1/4 de resolución**, con upsampling bilineal consciente de profundidad, sumado en el composite. Elimina el coste de los 12 pasos del shader de geometría y lo hace independiente del overdraw. Es la técnica estándar (y la razón por la que los motores no hacen volúmenes en el shader de opacos).
3. Añadir un early-out barato por píxel: sólo contribuir si `dot(viewDir, sunDir) > umbral` y atenuar por distancia, con jitter temporal (TAA/blue noise por frame) para que la mitad de píxeles no lo evalúen.
4. Reducir `sampleRealCloudShadow` de 5 taps a 1–2 taps en las rutas donde se llama dentro de bucles (los god rays), o muestrear directamente la textura precomputada del punto 1.

### 2.2 Sombra de nubes duplicada en 5 shaders

`sampleRealCloudShadow` aparece en `voxel.slang:211` y `:131`, `water.slang:78`, `avatar.slang:53`, `sky.slang:37`, `clouds.slang:59`. Cada uno paga la función completa. Unificar en una textura precomputada (punto 2.1) no solo arregla los god rays: reduce todos esos shaders a 1 muestra.

### 2.3 PCF: 16 taps × 2 cascadas

`common.slang:341-355` (`sampleCascadePoisson`, 16 taps con rotación por ruido) y `voxel.slang:89-98` que en la banda de mezcla muestrea **ambas** cascadas ⇒ 32 muestras de textura por fragmento. Opciones:

- Sustituir por `textureGather` (4 taps por instrucción) ⇒ 4 instrucciones para 16 muestras.
- Bajar a 8 taps con un kernel de mayor radio (visualmente casi idéntico tras el tonemap AgX).
- O usar sombras prefiltradas (VSM/ESM) para eliminar el bucle PCF por completo.

### 2.4 Inside-cloud fog en todos los fragments

`applyInsideCloudFog` (`common.slang:372`) se ejecuta siempre en `voxel.slang:304`, `water.slang:138`, `avatar.slang:99`, `sky.slang:84`, `clouds.slang:96`. Calcula `evalCloudDensity3D(camPos)` **antes** del early-out. Como `camPos` es el mismo para todos los píxeles del frame, esto es **constante por frame**: se puede calcular **una vez en CPU/uniform** y pasar un factor `fogStrength` (0 si la cámara no está en una nube) → el early-out se resuelve en el vertex shader o con un `if` uniforme (coherente, gratis en GPU).

### 2.5 Ruido para modular el albedo

`voxel.slang:186-202` ejecuta `fbm2D` (3 octavas = 12 `hash21`) o 2 ruidos por píxel en función del tile. Opciones: mover la modulación a **vertex attributes** (ya hay 32 bytes por vértice con margen para un `u8`), o precalcular un ruido 2D en una textura pequeña (64²/128²) y muestrearla con 1 tap.

### 2.6 Post-proceso: `pow` de más

`shaders/post.slang:99` convierte el resultado AgX de sRGB a lineal con `pow(x, 2.2)` **por canal** porque el swapchain es `B8G8R8A8_SRGB` y el hardware vuelve a codificar. Eso son **3 `pow` por píxel** (y `post.slang:65` ya hace otro `pow(x, 1.16)`). Alternativas:

- Usar un swapchain **UNORM** (no sRGB) y escribir directamente el valor display-referred (elimina 3 `pow`/píxel y el round-trip conceptual).
- O fusionar exponentes donde el `saturate`/`lerp` intermedio lo permita y usar aproximaciones polinómicas.

### 2.7 Sin LOD, sin oclusión, sombras cada frame

- No hay **LOD de chunks** (grep de `lod` en `crates/` = 3 referencias, ninguna de malla LOD). Con `render_distance = 8` hay ~600 chunks; todos se dibujan con la misma malla y el mismo shader. Un LOD de 2 niveles (o mallas simplificadas por distancia) reduce vértices y fragmentos en la periferia.
- No hay **oclusión** (HZB/portal). En un mundo plano con árboles, ocultar tras el terreno ahorra mucho.
- Las **2 cascadas de sombra** se re-renderizan completas cada frame (`renderer.rs:1203-1340`) aunque el sol es estático y el terreno no cambia (`day_cycle_enabled = false` por defecto). Cachear el shadow map y refrescarlo solo cuando cambie sol/geometría (o intercalar actualizaciones: 1 cascada por frame) ahorra ~1/3 del draw-call CPU y el ancho de banda del shadow pass.
- El shadow pass itera **todas** las `chunk_meshes` con test de distancia, no la lista ya culled (`visible_chunks`).

### 2.8 Presentación

`swapchain.rs:59-67` prefiere **IMMEDIATE** cuando VSync está off. `IMMEDIATE` produce *tearing*; **MAILBOX** (triple buffer) mantiene latencia baja sin tearing y es lo recomendable para "unlimited". Además, el swapchain sólo busca `B8G8R8A8_SRGB`: en un motor HDR conviene preferir también `A2B10G10R10`/`R16G16B16A16_SFLOAT` y exponer HDR10 si el monitor lo soporta (mejora visual importante, coste cero de GPU).

---

## 3. Rendimiento CPU / RHI — subidas, sincronización e I/O

### 3.1 `wait_idle()` en el camino de subida (el "hitch" clásico)

Cada llamada a `upload_chunk_mesh` que sustituye una malla existente hace **`self.ctx.wait_idle()`** (`renderer.rs:868`), que es `vkDeviceWaitIdle`. Lo mismo en `unload_chunk_meshes` (`:811`), `upload_prop_mesh` (`:820`), `rebuild_clouds_if_far` (`:938`), `rebuild_swapchain_if_needed` (`:979`) y `egui_pass` (`egui_pass.rs:235`, `:274`).

Con el presupuesto de malla de `main.rs:410` (**16 chunks/frame**), un frame de streaming puede ejecutar **hasta 16 `vkDeviceWaitIdle`** más los submits de cada buffer. Cada `wait_idle` vacía la cola completa: es la causa directa de los tirones al cargar/editar terreno.

**Solución estándar:** *graveyard* diferido — en vez de destruir inmediatamente, encolar el recurso con el número de frame y destruirlo cuando hayan pasado `FRAMES_IN_FLIGHT` (la fence ya garantiza que la GPU no lo usa). Elimina el 100% de esos `wait_idle`.

### 3.2 `immediate_submit()` por buffer

`GpuBuffer::new_device_local_with_data` (`resources.rs:50-84`) crea **un staging buffer nuevo**, lo llena, crea el buffer destino, ejecuta `ctx.immediate_submit(...)` y destruye el staging. `immediate_submit` (`context.rs:269-294`) hace *allocate command buffer → begin → fence → queue_submit → `wait_for_fences(u64::MAX)` → destroy fence → free command buffer*.

Una malla de chunk sólida = 2 buffers; con agua = 4 ⇒ **4 submits bloqueantes por chunk**; 16 chunks/frame ⇒ **hasta 64 submits bloqueantes por frame**, cada uno serializando CPU y GPU.

**Solución:** un **staging ring** persistente (uno por frame in flight), agrupar *todas* las subidas del frame en **un solo command buffer** y esperar **una sola fence** al principio del frame siguiente (no en el mismo frame). Reduce de ~64 sincronizaciones a ~1.

### 3.3 Romper un árbol: re-mallado y re-subida completos

`sim.rs:160` → `prop_mesh.break_tree_cell(hit.block_pos)` (`flora.rs:114`) hace:

1. `rebuild_tree_geometry()` — reconstruye **todos** los árboles del bosque desde cero (el propio doc-comment admite "~2-4 ms incluso para un bosque completo", `flora.rs:147-149`).
2. En `sim.rs:161-162`: `prop_colliders.clone()` (copia el `Vec` completo) y `build_raycast_cell_map()` **otra vez desde cero** (HashMap nuevo + un `Vec` por celda).
3. En `render_frame`: `upload_prop_mesh` → `wait_idle` + 2 `immediate_submit` subiendo **todo** el bosque de nuevo a VRAM.

Es decir: romper una hoja cuesta varios milisegundos de CPU + sincronización + una subida de varios MB. En un juego donde romper bloques es la acción principal, esto es crítico para la sensación de respuesta.

**Solución:** mallar los props por **chunk de 32³** (como el terreno), de modo que romper una celda solo re-malle y re-suba el chunk afectado; y hacer el re-mallado incremental (quitar del grafo de caras solo las caras de la celda) en lugar de full-rebuild. El índice de raycast puede actualizarse in situ (borrar las coordenadas de la celda) en vez de reconstruirse.

### 3.4 I/O de disco y zstd en el hilo principal

- `try_load_chunk` (`world.rs:173`) → `load_chunk_zstd` (`storage.rs:47`): `path.exists()` (syscall), `fs::read` (syscall), `zstd::decode_all`, y `ChunkStorage::from_dense` que llama a `set()` por cada vóxel distinto (hasta ~13k veces, cada una con búsqueda lineal en la paleta). Todo **en `tick()`**, en el hilo de simulación.
- `save_modified_chunks` / `unload_far_chunks` (`world.rs:182`, `:196`) → `save_chunk_zstd` (`storage.rs:16`): `to_dense()` (asigna 32 KB), **32.768 `extend_from_slice` de 2 bytes**, compresión zstd nivel 3 y escritura+rename. También en el hilo principal, disparado por `stream_chunks_around_player` en cada tick.
- El presupuesto es **8 cargas por tick a 60 Hz** (`sim.rs:152`), es decir hasta **480 cargas/s** con I/O sincronía.

**Solución:** hilo(s) de I/O con cola (canal) y `Tipo` "load/save chunk", que devuelvan `Chunk` ya descomprimido al hilo principal; presupuesto por frame basado en tiempo (p. ej. ≤1 ms) en vez de número de chunks. Igual para `build_3d_cloud_layer_mesh` (`renderer.rs:944`), que hoy se genera y sube en el hilo principal con `wait_idle`.

### 3.5 El escaneo de streaming se ejecuta 60 veces por segundo

`sim.rs:212-307` (`stream_chunks_around_player`), llamado desde `tick()` (`sim.rs:152`) y desde `new`/`switch_world`/`reset`:

- Recorre `(2r+1)²` celdas del disco (r=8 ⇒ ~201 celdas) × hasta 5 alturas ⇒ ~1.000 `has_chunk` (HashMap) **por tick**;
- asigna un `Vec` `needed` y lo **ordena** por distancia cada tick;
- `unload_far_chunks` recorre **todos** los chunks (~600), asigna otro `Vec` y puede escribir a disco.

**Solución:** recalcular solo cuando el jugador **cambia de chunk** (o cada 200–250 ms), mantener los candidatos en una cola de prioridad persistente, y separar "descubrir" (barato, por evento) de "cargar" (presupuestado).

### 3.6 Asignaciones de heap por frame (renderer)

En `render_frame` y asociados, cada frame asigna:

| Asignación | Ubicación |
|---|---|
| `visible_chunks: Vec` (capacidad = nº de chunks) | `renderer.rs:1060` |
| `all_emitters: Vec` | `renderer.rs:1061` |
| `build_wireframe_box_vertices() -> Vec` | `renderer.rs:1114` |
| `build_animated_avatar() -> Vec` (malla completa del avatar) | `renderer.rs:1126` |
| `build_first_person_held_item() -> Vec` | `renderer.rs:1128` |
| `pack_point_lights` → `ranked: Vec` + sort | `uniforms.rs:118-124` |
| `egui`: `vertices`, `indices`, `draw_cmds` | `egui_pass.rs:299-301` |
| `metrics.gpu_name.clone()`, `vulkan_version.clone()`, `present_mode.to_string()` | `renderer.rs:2009-2011` |
| ~25 `format!` en el HUD | `ui.rs` p. ej. `:1041-1190` |

No es catastrófico, pero son ~10 asignaciones por frame más una malla de avatar reconstruida cada frame. Reutilizar buffers (`Vec` en la estructura del renderer, `clear()` + `extend`) y cachear las cadenas de métricas (que no cambian nunca) es casi gratis.

### 3.7 `FrameMetrics::record_frame` ordena 120 elementos por frame

`time.rs:98-128`: cada frame hace push/pop en el `VecDeque`, suma, `fold` de mínimo, `fold` de máximo, **recolecta un `Vec` y lo ordena** para el 1% low. A 144 fps son ~144 sorts/s de 120 elementos más una asignación por frame. **Solución:** mantener suma/min/max incrementales y calcular el percentil solo cada N frames (o con un histograma de cubos, O(1)).

### 3.8 Bucle de eventos: CPU al 100% y render cuando la ventana está oculta

- `main.rs:141` fija `ControlFlow::Poll` y `about_to_wait` (`main.rs:944-948`) llama `request_redraw()` **siempre** ⇒ el bucle gira constantemente aunque no haya eventos.
- El limitador de FPS (`main.rs:627-643`) duerme y luego hace **spin** (`spin_loop` durante hasta 1 ms) ⇒ quema un núcleo de CPU con VSync apagado.
- No se maneja `WindowEvent::Occluded` ni la minimización ⇒ se sigue renderizando a pantalla completa oculta.

**Solución:** `ControlFlow::WaitUntil(next_frame_deadline)` para el limitador (sin spin), `Wait` cuando no hay nada que animar, y saltar el render si `occluded || minimized`.

### 3.9 Física: asignaciones por tick y colisionadores globales

- `PlayerController::step` (`controller.rs:180`) asigna `Vec::with_capacity(16)` (`:226`) y `Vec::with_capacity(48)` (`:244`) **cada tick** (60 Hz).
- `collect_world_colliders` (`aabb.rs:51-101`) asigna además `sub_boxes: Vec::with_capacity(24)` **en cada llamada**, y se le llama 3–4 veces por tick (probes de sneak + broadphase).
- `sampler.extra_colliders()` devuelve **todos** los colisionadores de props del mundo y `collect_world_colliders` los recorre **linealmente** en cada llamada (`aabb.rs:92-100`). Con cientos de árboles son decenas de miles de tests/s.
- `raycast_world` (`raycast.rs:83-84`) crea `sub_boxes` y `tree_boxes` (32 de capacidad) **por llamada**, y se llama al menos 1 vez por tick (mira) + 1 por frame (cámara 3ª persona).

**Solución:** scratch buffers reutilizables (un `SmallVec`/`Vec` en la struct del controlador y en el raycaster), y un **grid espacial** para `extra_colliders` (o reutilizar `tree_cells`, que ya es un HashMap espacial).

---

## 4. Meshing y estructuras de datos

### 4.1 Un `HashMap` y una división por vóxel

`VoxelWorld::get_block` (`world.rs:81-87`) hace `div_euclid`/`rem_euclid` (3+3 divisiones enteras) + **lookup en HashMap** por cada consulta. El mesher consulta el sampler muchísimo:

- `LocalSkyField::compute` (`mesher.rs:156-252`): 34×34 = 1.156 columnas × (24 bloques encima + 34 de la columna) ≈ **67.000 lecturas por chunk**, cada una un `HashMap` + divisiones.
- El greedy meshing pide el vecino de cada celda opaca (`mesher.rs:320-323`) y el AO de 4 esquinas (13 lecturas por cara expuesta, `mesher.rs:443-500`).

**Solución:** antes de mallar, copiar un bloque **34³ con padding** de los 6 chunks vecinos a un `[BlockId; 39304]` contiguo (una sola pasada, ~40k lecturas) y que `compute_face_ao_and_sky` y el sky field lean de ese array (`O(1)`, sin hashing). Reducción esperada del coste de mallado: **2–5×**. Complementario: `rustc-hash`/`hashbrown` con hasher Fx para el resto de lookups, y una caché de altura/luz por columna para no repetir el escaneo vertical de 24 bloques.

### 4.2 `ChunkStorage::get` divide en el camino caliente

```rust
let entries_per_word = 64 / bpe;   // división por valor no constante  (chunk.rs:41)
let word_idx = idx / entries_per_word;
```

`bpe` solo puede ser 4, 8 o 16 (potencias de dos), pero el compilador no lo sabe: emite una **división entera real** (20–40 ciclos) por acceso. En el mesher/física/raycast se ejecutan **millones** de estos por frame. **Solución:** guardar `shift` (= log2(64/bpe)) en `ChunkStorage` y usar `idx >> shift` + máscara constante, o una tabla de 3 entradas.

### 4.3 Serialización ineficiente y silenciosa

- `to_dense()` (`chunk.rs:124`) expande a 32 KB y `save_chunk_zstd` añade **byte a byte en bucle** (`storage.rs:31-35`): 32.768 `extend_from_slice` por chunk. Guardar `palette + índices` directamente y con `bytemuck` sería mucho más rápido y produciría archivos más pequeños.
- `from_dense` (`chunk.rs:146`) reconstruye llamando a `set()` por vóxel, cada uno con búsqueda lineal en la paleta. Se puede construir la paleta y empaquetar en una sola pasada.
- **Pérdida de datos silenciosa:** `load_chunk_zstd` devuelve `Ok(None)` ante magic/versión/payload inválidos (`storage.rs:54-75`) y el mundo regenera el chunk **encima**, perdiendo las ediciones del jugador. No hay checksum ni copia de seguridad. Recomendación: validar con CRC32, renombrar el archivo corrupto y avisar en el log/UI.
- `ChunkStorage::get` devuelve `BlockId::AIR` si el índice de paleta está fuera de rango (`chunk.rs:46`) y `BlockId::def()` devuelve la definición de AIR para IDs desconocidos (`block.rs:39-43`): un guardado de una versión futura se lee como aire y **se reescribe como aire**. Es una pérdida de datos en cadena. Recomendación: bloque "UNKNOWN" explícito y error recuperable.

### 4.4 Sin caché de mallas ni de LOD en disco

Cada arranque re-malla todo lo que se va cargando. Una caché de mallas en disco (hash del chunk + versión del mesher) acelera el arranque en mundos explorados, y el LOD ya mencionado reduce el coste a distancia.

---

## 5. Calidad de código y mantenibilidad

### 5.1 Funciones y archivos gigantes

- `TesseraRenderer::new` (`renderer.rs:178-700`) = **522 líneas**; `render_frame` (`renderer.rs:987-2015`) = **~1.030 líneas** con 5 pases, 13 binds de pipeline y toda la sincronización.
- Los 13 `create_*_pipeline` (`renderer.rs:2095-3024`) repiten el mismo próximo código: layout, vertex input, raster, blend, `create_graphics_pipelines(vk::PipelineCache::null(), ...)`. Un *builder* + un `PipelineCache` persistente reduce ~600 líneas y acelera el arranque.
- `resources.rs` tiene 6 constructores de `GpuImage` con ~40 líneas idénticas cada uno (alloc + bind + view).

**Sugerencia (estructural, sin prisa):** dividir `devand_render` en `pipelines/`, `passes/` (shadow, main, bloom, post, egui) y `frame/` (sync, graveyard, staging), y `devand_rhi` en `buffer.rs`, `image.rs`, `context.rs`.

### 5.2 Lints, formato, CI y toolchain

- **78 warnings** de clippy, todos de estilo: 23 `manual_is_multiple_of`, 21 `collapsible_if`, 7 `chunks_exact`, 5 `map_or`, 4 `manual_range_contains`, 3 `derivable_impls`, 2 `io_other_error`, 2 `too_many_arguments`, 3 `needless_range_loop`, etc. Añadir `[workspace.lints.clippy]` con `all = "warn"` y arreglarlos es media tarde.
- **188 diffs de `cargo fmt --check`** y no hay `rustfmt.toml`: el código está escrito a ~110–120 columnas con el ancho por defecto de 100. Añadir `rustfmt.toml` (`max_width = 110`, `edition = "2024"`) y ejecutar `cargo fmt` deja el árbol limpio y evita ruido en diffs.
- **No hay CI** (`.github/`, `.gitlab-ci.yml`…), ni `rust-toolchain.toml` (la build depende del toolchain instalado), ni `deny.toml`/`cargo-audit` (no se vigilan CVE ni licencias de 721 crates), ni `.editorconfig`.
- **4 tests** (`controller.rs:622`, `clouds.rs:285`, `flora.rs:822`, `chat.rs:581`) para 15.7k líneas. Faltan tests de lo más delicado y de lo que más se toca:
  - `ChunkStorage` (get/set/repack y roundtrip `to_dense`↔`from_dense`),
  - `storage.rs` (guardar→cargar chunk; corruptos/versión),
  - mesher (greedy: número de caras de un cubo aislado, AO en esquinas, water),
  - raycast DDA (`raycast.rs`),
  - streaming de sim (chunks requeridos por distancia, unload),
  - `world_meta`/`config` (IDs saneados, settings corruptos),
  - `uniforms::pack_point_lights` (orden, límite de 64, filtro por radio).
  Con esos 7–8 módulos cubiertos, refactorizar el mesher/streaming deja de ser arriesgado.

### 5.3 `unsafe` sin justificar

46 apariciones de `unsafe` (48 en `renderer.rs`, 35 en `resources.rs`, 27 en `context.rs`) y **un solo** comentario `SAFETY`. En código Vulkan cada bloque debe tener su invariante escrito (¿qué garantiza que el handle es válido? ¿qué sincroniza?). Es documentación + disciplina de revisión, coste cero.

### 5.4 Errores silenciosos y pérdida de datos

- 26 `let _ =` descartando `Result`; 17 en cliente/launcher (guardado de settings, guardado de mundo, `set_fullscreen`, etc.).
- `GameSettings::load_or_default` (`config.rs:151-156`) descarta un `settings.ron` corrupto sin avisar y vuelve a defaults.
- `list_worlds` (`world_meta.rs:96-99`) ignora en silencio los `world.ron` que no parsean: el mundo "desaparece" de la lista sin explicación.
- **No hay autoguardado**: `save_world()` solo se llama al salir, cambiar de mundo, resetear o descargar chunks. Un cierre inesperado pierde todas las ediciones desde el último unload.
- **Device lost**: si `render_frame` devuelve error (`main.rs:604-605`), se loguea y se sigue intentando **cada frame** ⇒ spam de log y app colgada. Detectar `VK_ERROR_DEVICE_LOST`, guardar y salir con un mensaje claro.

### 5.5 Seguridad: `WorldMeta.id` usado como ruta sin sanear

`list_worlds` lee `id` **del contenido** de `world.ron` (`world_meta.rs:96-98`) y `world_dir` lo concatena directamente (`world_meta.rs:77`). `delete_world` hace `remove_dir_all` sobre esa ruta. Un `world.ron` corrupto o manipulado con `id = "../../.."` permite leer/escribir/borrar fuera de `worlds/`. `create_world` sí sanea (`sanitize_world_id`), pero la carga no. Es un juego local, pero es una validación de una línea y evita sustos.

### 5.6 Truncado silencioso de buffers

`GpuBuffer::write_bytes` (`resources.rs:86-93`) recorta a `slice.len()` **sin avisar**. `line_vbuf` son 128 vértices fijos (`renderer.rs:549`) y `avatar_vbuf` 3.072 (`renderer.rs:556`), con `min(max_verts)` en `:1133-1138`: si un modelo crece, se trunca la malla en silencio. Mejor `debug_assert!` + crecimiento automático o error explícito.

### 5.7 Features de Vulkan asumidas

`context.rs:209-232` habilita `bufferDeviceAddress`, `drawIndirectCount`, `descriptorIndexing`, `runtimeDescriptorArray`, `descriptorBindingPartiallyBound` **sin consultar** `vkGetPhysicalDeviceFeatures2`, y `DeviceCapabilities` reporta `supports_bda: true` y `supports_draw_indirect_count: true` hardcodeados (`context.rs:179-180`). En GPUs que no los soporten, la creación del device falla y la app muere en `expect("Failed to initialize Vulkan renderer")` (`main.rs:681`). Tampoco se usa `VK_EXT_memory_budget` ni se valida `maxSamplerAnisotropy` (se pide 16.0 fijo, `resources.rs:497`).

### 5.8 Shaders: caché por mtime y `slangc` en runtime

`shader.rs:57-128` compila Slang **en tiempo de ejecución** (subproceso `slangc`) y cachea por **fecha de modificación**:

- `mtime` es frágil (git checkout, cambios de reloj, DST) → recompilaciones espurias o **stale cache**.
- `find_slangc` está cableado a Windows (`slangc.exe`, `C:\VulkanSDK`, `Bin`) ⇒ Linux/macOS no funcionan, pese a que el README se presenta como Vulkan portable.
- Escribe en `shaders/compiled/` **dentro del árbol de código** ⇒ falla en instalación de solo lectura.
- No hay `spirv-val` pese al comentario "returns validated".

**Solución:** precompilar en `build.rs` con hash de contenido (fuente + `common.slang` + versión de `slangc`) e `include_bytes!`, o como mínimo cachear por hash en el directorio de caché del usuario. Además, `vk::PipelineCache::null()` en cada `create_graphics_pipelines` (`renderer.rs:3017`) implica recompilar pipelines en cada arranque: una `PipelineCache` persistida en disco elimina ese coste.

### 5.9 i18n a medias y otros detalles

- Existe `devand_core::i18n::Strings` con 9 cadenas (EN/ES) y el selector de idioma en Ajustes, pero **solo el menú principal** lo usa (`ui.rs:144`); ajustes, controles, HUD de debug, chat, notificaciones y el launcher están hardcodeados en inglés. O se completa (tabla por sección, idealmente con interpolación) o se elimina el selector para no prometer lo que no hay.
- Los keybinds se guardan como `String` y se re-parsean con ~60 comparaciones en cada `is_action_down` (`keybind.rs:161-227`), llamado ~6 veces por frame. Cachear `KeyCode` y recalcular solo al reasignar.
- `hecs::World` mantiene **una sola entidad** (`sim.rs:40`). Es correcto de cara a futuro (NPCs/networking), pero hoy paga `Ref`/`RefMut` con chequeos atómicos en cada `player()`/`player_mut()` varias veces por tick. Si no va a haber más entidades a corto plazo, un `PlayerController` directo en `TesseraSim` simplifica y acelera; si va a haberlas, documentar el plan.
- El launcher (`crates/tessera_launcher/src/main.rs`, 1.123 líneas) mezcla UI y lógica de mundos; ya usa `std::thread::spawn` para lo pesado (bien), pero conviene separar `ui/` y `worlds/`.

---

## 6. Rendimiento de build y dependencias

### 6.1 721 nodos y 14 duplicados

`cargo tree` resuelve **721** nodos para el workspace. Duplicados relevantes: `glam 0.25` (vía iced) **y** `glam 0.30` (motor), `gpu-allocator 0.27` **y** `0.28`, `hashbrown` ×4, `thiserror` ×2, `windows-sys` ×2, `syn` ×2, `miniz_oxide` ×2, y **dos stacks de fuentes** completos (`font-types/read-fonts/skrifa` ×2). Cada duplicado es compilación y tamaño de binario extra.

### 6.2 Dos stacks gráficos

El cliente usa **ash** (Vulkan) y el launcher usa **iced → wgpu 27 + naga** (un segundo stack gráfico completo). Consecuencias: tiempos de build (sobre todo limpios), tamaño del launcher, y dos rutas de GPU que mantener/probar. Opciones, de mejor a peor:

1. **Renderizar el launcher con el propio RHI del motor** (ya hay branding Devand y un renderer HDR; el launcher solo necesita UI+background).
2. Usar el backend **tiny-skia** de iced (software) para el launcher: iced 0.14 permite `iced_renderer` con tiny-skia sin wgpu.
3. Aceptarlo pero **aislar el launcher en su propio workspace** (o `default-members` con el cliente) para que `cargo build`/CI del juego no compilen wgpu.

Además, `iced` se declara con `features = ["image", "tokio"]` (`Cargo.toml:45`). En el launcher **no aparece ningún `async`/`.await`**: el feature `tokio` parece innecesario (verificar con `cargo tree -e features`) y elimina un runtime async entero del build.

### 6.3 Perfiles de compilación

`Cargo.toml:47-56`:

```toml
[profile.dev] opt-level = 1
[profile.dev.package."*"] opt-level = 3
[profile.release] lto = "thin"; codegen-units = 1; opt-level = 3
```

Bien encaminado. Faltaría:

- `strip = "symbols"` (o `"debuginfo"`) en release: menos tamaño de binario, mejor caché de instrucciones.
- `panic = "abort"` en release si no se depende de `catch_unwind` (menos código y sin unwinding de pánico en el juego).
- Valorar `lto = "fat"` con `codegen-units = 1` (mejor rendimiento a cambio de compilación más lenta) y medir; `opt-level = 3` en dev para dependencias ya está.
- Para iteración: `[profile.dev.package.devand_render] opt-level = 3` (el renderer y el mesher son lo más caliente en dev).

---

## 7. Hoja de ruta priorizada

### P0 — Quick wins (≈1–3 días, ganancia inmediata)

| Acción | Dónde | Ganancia estimada | Esfuerzo |
|---|---|---|---|
| Sombra de nubes precomputada en textura 2D (1 tap) | `common.slang`, `voxel/water/avatar/sky/clouds.slang`, `renderer.rs` | **Muy alta** (fragment shader) | Medio |
| God rays a media resolución en pase propio + upsampling por profundidad | `voxel.slang:102-148,291`, `renderer.rs` | **Muy alta** | Medio |
| Graveyard diferido: eliminar `wait_idle` al destruir mallas | `renderer.rs:811,868,938`, nuevo en RHI | **Muy alta** (elimina hitches) | Bajo |
| Staging ring + 1 submit/frame para subidas | `resources.rs:50-84`, `context.rs:269-294` | **Alta** | Medio |
| Cachear la lista de mundos (no leer disco por frame) | `ui.rs:438` | **Alta** (I/O en el render) | **Muy bajo** |
| `FrameMetrics` sin asignar/ordenar por frame | `time.rs:98-128` | Media | Muy bajo |
| No renderizar si está minimizado/ocluido; `ControlFlow::WaitUntil` sin spin | `main.rs:141,627-643,944-948` | Media (CPU/batería) | Bajo |
| Early-out uniforme de `applyInsideCloudFog` (factor por frame) | `common.slang:372`, uniform | Media | Bajo |

### P1 — Semana de trabajo

1. **IO y streaming fuera del hilo principal** (canal + worker), presupuesto por tiempo.
2. **Escaneo de streaming por evento** (cambio de chunk / cada 250 ms) y sin asignar cada tick.
3. **Props por chunk** + re-mallado incremental al romper árbol.
4. **Mesher con bloque 34³ paddeado** + `ChunkStorage` con shifts + `from_dense`/`to_dense` lineales.
5. **Scratch buffers** en física/raycast + grid espacial para `extra_colliders`.
6. **PCF con `textureGather`** o 8 taps; sombras cacheadas/alternas por cascada.
7. **Presentación**: preferir `MAILBOX`, soportar formatos HDR del swapchain.
8. **post.slang**: eliminar el `pow` extra (swapchain UNORM o fusión de exponentes).
9. **Tests** de mesher/storage/raycast/streaming + **CI** con `fmt --check`, `clippy -D warnings`, `test`, `cargo deny`.
10. **Autoguardado** (cada 60–120 s o al descargar chunks) y manejo de `device lost`.

### P2 — Estructural (2–4 semanas, calidad a largo plazo)

1. Dividir `devand_render` (`pipelines/`, `passes/`, `frame/`) y `devand_rhi` (`buffer/image/context`), con *builder* de pipelines.
2. Precompilar SPIR-V en `build.rs` (hash de contenido) + `PipelineCache` persistente + `spirv-val`.
3. Decidir el launcher: RHI propio, tiny-skia, o workspace separado; quitar `tokio` de iced.
4. `[workspace.lints]`, `rustfmt.toml`, `rust-toolchain.toml`, `deny.toml`, `.editorconfig`.
5. Manejo de errores tipado (`thiserror`) en `devand_core`/`devand_rhi`; validación de features y rutas.
6. LOD de chunks + oclusión (HZB) para `render_distance` 8–20.
7. Revisar `hecs` (poblarlo de verdad o simplificar) y preparar simulación/autoridad para multijugador.

---

## 8. Cómo medir antes y después

Sin instrumentación, todo lo anterior es teoría. El propio proyecto ya tiene telemetría (`F3`): `gpu_ms`, `sim_ms`, `render_cpu_ms`, draw calls, triángulos.

1. **GPU**: capturar con RenderDoc/Nsight Graphics/Radeon GPU Profiler un frame en el spawn. Comparar el coste de `fsMain` con `god_rays_strength = 0` vs `0.85` (uniform ya existente): la diferencia es directamente el coste de los god rays. Objetivo: <5 ms en la GPU objetivo.
2. **CPU**: añadir spans de `tracing` alrededor de `build_dirty_meshes`, subida de mallas, carga/guardado de chunks y `egui`. Ya hay `tracing` configurado; `metrics.sim_ms`/`render_cpu_ms` dan el marco.
3. **Mallado**: un test de benchmark (`criterion`) que mida `mesh_chunk` sobre un chunk de terreno fijo; sirve de red de seguridad al optimizar.
4. **Hitches**: registrar el percentil 99.9 de frametime (no solo 1% low) mientras se vuela a sprint (24 m/s) para provocar streaming.
5. **CI** (ejemplo de pasos, sin necesidad de GPU): `cargo fmt --all --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace`, `cargo deny check`, y `cargo build --release --workspace` en Windows + Linux.

---

## Apéndice A — Comandos ejecutados (evidencia)

```text
cargo clippy --workspace --all-targets --message-format=short   → 0 errores, 78 warnings distintos
cargo test --workspace                                          → 4 tests, 0 fallos
cargo fmt --check                                               → 188 diferencias
cargo tree --offline -e normal                                  → 721 nodos
cargo tree -d --offline                                         → 14 crates duplicados
```

No se ejecutó el juego (requiere GPU y `slangc`); el análisis de shaders es estático y las cifras de ALU son estimaciones derivadas del código, marcadas como tales.

## Apéndice B — Dónde mirar primero (mapa de calor)

| Prioridad | Archivo | Motivo |
|---|---|---|
| 1 | `shaders/common.slang`, `shaders/voxel.slang` | sombra de nubes analítica × god rays ×16 |
| 2 | `crates/devand_render/src/renderer.rs` | `wait_idle`, subidas, pases, 2.916 líneas |
| 3 | `crates/devand_rhi/src/resources.rs` + `context.rs` | staging por buffer, `immediate_submit` bloqueante |
| 4 | `crates/tessera_sim/src/sim.rs` | streaming + I/O en tick |
| 5 | `crates/devand_voxel/src/{mesher,chunk,storage}.rs` | hashing/división por vóxel, serialización |
| 6 | `crates/devand_voxel/src/flora.rs` | re-mallado completo al romper |
| 7 | `crates/tessera_client/src/ui.rs` | I/O por frame en el panel de mundos |
| 8 | `crates/tessera_client/src/main.rs` | bucle, limitador FPS, manejo de errores |

## Apéndice C — Nota sobre el alcance

Este documento **no modifica código**. Verificado con `git status`: aparte de este archivo nuevo, el árbol contiene cambios de **otro proceso** (`devand_core/src/{config,lib,time,keybindings}`, `devand_physics/src/{aabb,lib}`, `tessera_client/src/{chat,ui,inventory}`) que este análisis **no** ha tocado ni revertido. Cualquier cambio propuesto arriba queda a decisión del autor del proyecto.
