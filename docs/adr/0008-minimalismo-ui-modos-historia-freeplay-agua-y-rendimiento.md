# ADR-0008: Minimalismo UI Anti-Slop, Modos Historia y Freeplay, Agua Celular, Sub-Vóxeles Texturizados y Rendimiento

- **Estado**: Aceptado *(evoluciona y refina criterios de GUI de ADR-0005 y ADR-0007)*
- **Fecha**: 2026-11-28
- **Crates / Módulos afectados**: `crates/devand_core/src/{world_meta,config}.rs`, `crates/devand_physics/src/controller.rs`, `crates/devand_voxel/src/{world,flora,mesher}.rs`, `crates/tessera_sim/src/sim.rs`, `crates/devand_render/src/{chips,clouds,pixel_terrain,renderer}.rs`, `shaders/{water,voxel,clouds,sky}.slang`, `crates/tessera_client/src/{ui_theme,ui,inventory,chat,skin_studio,main}.rs`, `crates/tessera_launcher/src/{main,screens}.rs`

## Contexto

Tras `v0.8.0-alpha`, las sesiones de juego real y la auditoría visual completa identificaron cinco áreas donde el proyecto debía dar un salto de madurez hacia un juego de supervivencia voxel atemporal y fluido:

1. **Ruido visual «sci-fi / slop» y duplicación del creador de skins**:
   - Los paneles octogonales biselados a 45°, divisores escalonados, esquinas triangulares en slots, subtítulos redundantes en el Menú Principal, marcas de agua fijas en HUD y mantener el creador de skins duplicado en Launcher, Menú Principal y Menú de Pausa recargaban la experiencia y fragmentaban la navegación.
2. **Ausencia de separación real entre juego de supervivencia y construcción libre**:
   - Todos los mundos compartían las mismas reglas (vuelo siempre disponible, rotura instantánea e inventario infinito), sin diferenciar una experiencia de supervivencia con progresión (**Story**) de un modo creativo ágil (**Freeplay**).
3. **Destrucción de bloques, agua estática y árboles rígidos**:
   - Los fragmentos al romper bloques eran pequeños restos genéricos sin estructura ni rebote físico real; el agua no fluía ni arrastraba al nadador; y los árboles aún mostraban siluetas verticales estrechas o troncos secos poco expresivos.
4. **Oportunidades clave de rendimiento CPU/GPU**:
   - La geometría de props se dibujaba sin culling espacial fino por región `32×32 m`, los chunks opacos no se ordenaban de adelante hacia atrás (*front-to-back*) para maximizar *Early-Z*, `mesher.rs` asignaba buffers temporales repetidamente por chunk y las actualizaciones rápidas de skin aún podían forzar `vkDeviceWaitIdle`.

## Decisión

1. **Minimalismo atemporal en obsidiana ahumada y Skin Studio exclusivo del Menú Principal**:
   - Se simplifica radicalmente `crates/tessera_client/src/ui_theme.rs` (preservando la API pública para cero roturas): paneles redondeados de `6 px` en obsidiana ahumada con borde sutil de `1 px` (`rgba(255, 255, 255, 22)`), divisores horizontales limpios de `1 px`, desaparición de muescas de esquina en slots y deslizadores de riel delgado (`3 px`) con perilla circular `HUESO`.
   - Se elimina el creador de skins del **Tessera Launcher** (`tessera_launcher`) y del **Menú de Pausa**, consolidándolo exclusivamente en el **Menú Principal** (`ClientUiState::is_skin_studio_open()`).
   - El Menú Principal queda despejado con selector directo `Story | Freeplay` sin subtítulos ni logos redundantes; el Inventario pasa a una cuadrícula compacta de 9 columnas solo con iconos 3D reales alineada 1:1 con la barra rápida; y el HUD elimina marcas de agua fijas con desvanecimiento automático de etiqueta del ítem.
2. **Modos `GameMode::Story` (Supervivencia) vs `GameMode::Freeplay` (Creativo) + Doble `Space`**:
   - `crates/devand_core/src/world_meta.rs` y `config.rs` añaden `GameMode::{Story, Freeplay}` (con `#[serde(default)]` retrocompatible para `world.ron` y `settings.ron`), junto con persistencia de `player_health`, `player_air` y `survival_counts`, y comando `/gamemode`.
   - **Freeplay**: vuelo activado/desactivado mediante doble pulsación de `Space` dentro de `0.32 s` (`MoveInput::double_tap_fly`), aterrizaje automático suave al descender sobre suelo sólido, rotura instantánea y colocación infinita.
   - **Story**: vuelo estrictamente bloqueado (`allow_fly = false`), minado progresivo según dureza del material (`0.06 s–0.80 s`) con arco indicador en la mira, inventario finito con stacks acumulables al picar, daño por caída (`> 12 m/s`), medidor de oxígeno submarino (`12 s`) con ahogamiento y reaparición limpia.
3. **Fragmentación en `3×3×3` sub-vóxeles texturizados con física de rebote (`chips.rs`, `sim.rs`, `renderer.rs`)**:
   - Al romperse un bloque, se fragmenta en hasta **27 mini-vóxeles** estructurados en rejilla `3×3×3` que heredan exactamente las 6 caras reales del atlas PBR `32×32` (`face_tiles: [u8; 6]`), caen bajo gravedad `-18.5 m/s²` y rebotan físicamente (`0.36` de restitución) contra el suelo real (`floor_y`), congelándose por completo en pausa.
4. **Agua celular con corrientes, olas Gerstner de 4 armónicos y árboles botánicos**:
   - `VoxelWorld::step_water_flow` simula caída vertical y expansión horizontal acotada (`<= 3` bloques) sin inundaciones infinitas, mientras `sample_water_current` alimenta `MoveInput::water_current` para empujar suavemente al nadador (acompañado de estabilización Arquímedes en superficie y salida ágil a orillas de 1 bloque).
   - `shaders/water.slang` adopta olas **Gerstner de 4 armónicos**, reflejos modulados por mapa de sombras y copas de árboles, y cáusticas submarinas de doble capa; `shaders/voxel.slang` añade macro-variación natural y `pixel_terrain.rs` refina superficies orgánicas.
   - `crates/devand_voxel/src/flora.rs` rediseña botánicamente los 4 tipos de árbol: copas horizontales generosas (`ry = 0.54 * rx`), troncos en S con contrafuertes, abedules gemelos, coníferas con huecos naturales de luz y arces dorados sustituyendo los troncos secos sin follaje.
5. **Nubes de 5 niveles y paquete de rendimiento CPU + GPU**:
   - `clouds.rs` / `clouds.slang` pasan a **5 niveles de altura** generados mediante *domain-warped 3-octave billow FBM* con oclusión de grietas y dispersión Henyey-Greenstein doble, acompañados de un gradiente Rayleigh/Mie más rico en `sky.slang`.
   - **Optimización integral**:
     - Particionado espacial de props en regiones `32×32 m` (`PropRegionMesh`) con frustum culling tanto en el pase de sombras CSM como en el render principal.
     - Ordenamiento *front-to-back* de chunks opacos para maximizar el rechazo **Early-Z** en GPU.
     - Reutilización de memoria *thread-local* (`MesherScratch`) en `devand_voxel/src/mesher.rs` reduciendo asignaciones durante el meshing paralelo.
     - Eliminación de `vkDeviceWaitIdle` al actualizar texturas de skin en vivo en `renderer.rs`.

## Alternativas consideradas

1. **Mantener el creador de skins en Launcher, Menú Principal y Pausa simultáneamente**:
   - *Ventajas*: acceso desde cualquier pantalla.
   - *Motivo de descarte*: triplica mantenimiento UI, rompe la inmersión durante la pausa de partida y duplica código entre `iced` y `egui`; centralizarlo en el Menú Principal (con vista 3D real del motor) da una única fuente de verdad más limpia.
2. **Simulación de agua por volumen fluido completo (Navier-Stokes / altura continua)**:
   - *Ventajas*: física fluida hiperrealista.
   - *Motivo de descarte*: coste CPU/memoria incompatible con chunks `32³` en mundo `Y = -512..=512`; la simulación celular acotada (`<= 3` bloques) combinada con `sample_water_current` y olas Gerstner en GPU ofrece corriente jugable, cascadas creíbles y presupuesto constante.
3. **Dejar partículas de ruptura simples de 1 cara sin colisión de suelo**:
   - *Ventajas*: menos vértices por rotura.
   - *Motivo de descarte*: los 27 sub-vóxeles `3×3×3` con las 6 caras PBR reales y rebote en `floor_y` convierten cada bloque destruido en un momento táctil icónico del motor sin salir del buffer dinámico existente.

## Consecuencias

- **Positivas**:
  - Interfaz serena, legible y libre de adornos innecesarios tanto en Menú Principal como en juego activo, con una sola casa coherente para el Skin Studio.
  - Dos modos de juego auténticos y persistentes (**Story** con supervivencia real y **Freeplay** creativo con doble `Space`), elevando Tessera de prototipo técnico a experiencia jugable completa.
  - Mejora simultánea en calidad visual (sub-vóxeles texturizados, agua Gerstner, árboles botánicos, nubes de 5 niveles) y eficiencia GPU/CPU (`PropRegionMesh` frustum culling, Early-Z front-to-back, `MesherScratch` y actualización de skin sin stalls Vulkan).
- **Compromisos / Riesgos**:
  - La coexistencia de reglas `Story` y `Freeplay` exige validar ambos modos en tests de física, simulación y UI (p. ej. bloqueo de vuelo en `Story` vs doble `Space` en `Freeplay`, y persistencia retroactiva de mundos antiguos sin `game_mode`).
  - La expansión celular del agua acotada a 3 bloques evita inundaciones accidentales, pero en el futuro puede requerir soporte explícito de niveles de flujo visuales si se añaden ríos generados proceduralmente.
