# ADR-0007: GUI Artesanal Tessera v2, Iconos Voxel 3D Isométricos y Estudio de Skins Píxel a Píxel `64×64`

- **Estado**: Aceptado
- **Fecha**: 2026-11-28
- **Crates / Módulos afectados**: `crates/devand_core/src/config.rs`, `crates/devand_render/src/{skin,avatar,renderer}.rs`, `crates/tessera_client/src/{ui_theme,block_icons,ui,inventory,chat,skin_studio,main}.rs`, `crates/tessera_launcher/src/{main,screens,news}.rs`, `assets/fonts/`

## Contexto

Con el motor PBR `32×32`, la luz diurna `3.5:1` y el soporte inicial de skins `64×64` ya estables en `v0.7.0-alpha`, la experiencia de usuario presentaba tres límites estructurales claros:

1. **Aspecto genérico de `egui` por defecto y falta de iconos 3D reales**:
   - Aunque la paleta Tessera v2 estaba presente, usar la fuente predeterminada de `egui`, cajas rectangulares con bordes estándar, botones grises opacos, un recuadro gris permanente en el chat e iconos 2D planos en la hotbar e inventario hacía que la interfaz desentonara frente a la calidad artesanal del mundo 3D.
   - Mantener iconos PNG pre-renderizados a mano para cada bloque y compuesto esculpido se desincroniza en cuanto cambia un píxel en `pixel_terrain.rs`, `pixel_masonry.rs` o `pixel_flora.rs`.
2. **Personalización de skins aún restringida a paletas cerradas**:
   - Elegir solo entre 6 tonos fijos por atributo limitaba la creatividad del jugador; el objetivo de producto es libertad total: cualquier color RGB/HSV/Hex, estilos de ropa y ojos, lentes 3D, brazos delgados (`slim_arms`), edición directa **píxel a píxel sobre el atlas `64×64`** y una biblioteca reutilizable de skins `.png`.
3. **Latencia de E/S al pintar en tiempo real sobre una vista previa 3D**:
   - Guardar en disco y recodificar PNG en cada evento de arrastre del ratón mientras el usuario pinta a 144 FPS sobre el lienzo `64×64` provocaría tirones y desgaste innecesario de disco, rompiendo la sensación instantánea sobre el personaje 3D giratorio.

## Decisión

1. **Tipografía IBM Plex embebida y biblioteca artesanal de widgets sobre `egui` (`crates/tessera_client/src/ui_theme.rs`)**:
   - Se embeben las fuentes oficiales (`IBMPlexSans-Regular`, `IBMPlexSans-SemiBold`, `IBMPlexMono-Regular`) directamente en el binario mediante `include_bytes!`, eliminando por completo la tipografía predeterminada de `egui` sin depender de fuentes instaladas en el sistema operativo.
   - Se construye un módulo de diseño dedicado `ui_theme.rs` sobre el `Painter` vectorial de `egui`:
     - Paneles de basalto biselados a 45° (`chamfered_poly`) y divisores de incisión escalonada coherentes con `motivo-de-incisiones.svg`.
     - Velos atmosféricos horizontales en gradiente (`paint_horizontal_scrim`) para el Menú Principal cinematográfico sin recortes rectangulares opacos.
     - Controles 100 % pintados a medida (`cta_button`, `nav_item`, `toggle_switch`, `slider_row`, `pill_tab`, `preset_card`), chat flotante con auto-desvanecimiento (cero caja gris persistente), inventario artesanal con pestañas e inspector 3D, y ajustes organizados por pestañas.
2. **Rasterizador CPU de iconos 3D isométricos `64×64` derivado del atlas PBR real (`crates/tessera_client/src/block_icons.rs`)**:
   - Al arrancar el cliente se genera en CPU una textura `64×64` por cada uno de los 18 ítems de `ALL_INVENTORY_ITEMS` muestreando directamente el resultado de `build_pbr_texture_suite()`:
     - Bloques sólidos: proyección isométrica 2:1 de 3 caras (superior, izquierda, derecha) con sombreado direccional coherente.
     - Compuestos esculpidos (`CARVED_PILLAR`, `LANTERN_POST`, `STONE_SLAB`, `TIMBER_BEAM`, `MOSSY_PLINTH`): rasterización real de sus sub-vóxeles `4×4×4` (`SubVoxelGrid::for_block`).
     - Flora botánica: sprite alfa `32×32` reescalado limpio con sombra suave de apoyo.
   - Los iconos se registran una sola vez en `egui` y alimentan tanto la hotbar de 9 slots como la cuadrícula y el inspector 3D del Inventario (`E`).
3. **Diseñador Libre RGB + Pintor Píxel a Píxel `64×64` con subida directa a GPU y biblioteca compartida `config/skins/*.png`**:
   - **Esquema libre retrocompatible (`crates/devand_core/src/config.rs`)**: `PlayerSkinConfig` mantiene `#[serde(default)]` y los enums rápidos existentes, añadiendo 8 canales RGB arbitrarios (`skin`, `hair`, `eye`, `shirt`, `trim`, `pants`, `boots`, `scarf`), 8 plantillas (`SkinPreset`), 7 peinados 3D (añadiendo `Spiky` y `None`), 6 estilos de vestimenta (`OutfitStyle`), 4 estilos de ojos (`EyeStyle`), lentes 3D (`show_glasses`), bufanda, mochila y brazos delgados (`slim_arms`).
   - **Pintor en vivo (`crates/tessera_client/src/skin_studio.rs`)**:
     - Selector HSV 2D + entrada Hex `#RRGGBB` + botón `Randomize`.
     - Lienzo interactivo `64×64` con zoom por región (`Head`, `Torso`, `Arms`, `Legs`, `Full 64×64`) y guías UV exactas.
     - Herramientas completas: lápiz `1–3 px` con interpolación de Bresenham, bote de relleno acotado a la cara UV activa, cuentagotas, sombreado/iluminado, borrador, simetría `Mirror X` e historial Undo/Redo de 64 pasos.
     - Vista previa **3D giratoria** en vivo con tira HUD flotante (`Full Body` / `Head Zoom` / `Back`, ítem en mano `Empty` / `Lantern` / `Grass` y rotación manual o `Auto-Spin`).
   - **Desacoplamiento GPU vs Disco (`TesseraRenderer::update_player_skin_rgba` + `config/skins/*.png`)**:
     - Durante el pintado interactivo, `skin_studio.rs` muta el buffer en memoria `canvas_rgba` (`64×64×4` bytes) y llama directamente a `TesseraRenderer::update_player_skin_rgba(&[u8])`, actualizando `uSkinTex` en GPU sin tocar disco (latencia instantánea incluso a 144 FPS).
     - Solo al pulsar guardar/exportar/importar se escribe un PNG estándar `64×64` en `config/skins/`, creando una biblioteca única compartida 1:1 entre el cliente y el **Tessera Launcher** (guardar, cargar, editar, duplicar, borrar e importar PNG `64×64` o `64×32`).

## Alternativas consideradas

1. **Reemplazar `egui` por un motor HTML/WebView o framework UI separado para el juego**:
   - *Ventajas*: CSS nativo para animaciones y layouts complejos.
   - *Motivo de descarte*: introduce sobrecarga de IPC/memoria y rompe el renderizado directo dentro del swapchain Vulkan a 144+ FPS; combinar IBM Plex embebido + primitivos vectoriales custom (`ui_theme.rs`) sobre `egui` ofrece estética editorial a medida con coste CPU sub-milisegundo.
2. **Pre-renderizar iconos de inventario en PNG estáticos o con un pass GPU offscreen adicional**:
   - *Ventajas*: cero código de rasterización CPU (si son PNG) o iluminación PBR completa con sombras (si es pass GPU).
   - *Motivo de descarte*: los PNG manuales se quedan obsoletos ante cada iteración de pixel art, y un pass GPU dedicado requiere render targets, pipelines y sincronización extra; el rasterizador CPU `64×64` corre una sola vez al arrancar en milisegundos, siempre coincide al píxel con `atlas.rs` y funciona igual en Windows, macOS MoltenVK y tests headless.
3. **Guardar un PNG temporal en disco en cada pincelada y recargarlo desde archivo**:
   - *Ventajas*: un único camino de carga desde archivo.
   - *Motivo de descarte*: bloquea el hilo principal con compresión/E/S en cada frame de arrastre y arruina la respuesta en vivo del pintor; `update_player_skin_rgba` separa la memoria caliente de edición de la persistencia en `config/skins/*.png`.

## Consecuencias

- **Positivas**:
  - Identidad visual de estudio inconfundible en cada pantalla del cliente (tipografía IBM Plex embebida, basalto biselado, gradientes atmosféricos y cero artefactos de `egui` default).
  - Iconos 3D isométricos 100 % fieles a las texturas PBR `32×32` y a los compuestos esculpidos `4×4×4`, auto-actualizados sin mantenimiento manual.
  - Estudio de skins de libertad total (RGB/HSV/Hex + pintor píxel a píxel `64×64` a velocidad nativa con vista previa 3D giratoria) y biblioteca `.png` estándar interoperable entre juego y Launcher.
- **Compromisos / Riesgos**:
  - Embeber las 3 variantes de IBM Plex incrementa el tamaño del binario del cliente en unos pocos cientos de kilobytes, un coste despreciable frente a la garantía de renderizado tipográfico idéntico en Windows y macOS.
  - Al no incluir glifos especiales ausentes en el subconjunto embebido, los widgets deben mantener higiene estricta de caracteres (ASCII/latino seguro o trazado vectorial en `ui_theme.rs`) para evitar cajas vacías (*tofu*).
