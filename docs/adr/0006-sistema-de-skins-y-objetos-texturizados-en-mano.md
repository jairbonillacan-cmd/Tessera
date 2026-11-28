# ADR-0006: Sistema de Skins `64×64`, Objetos PBR `32×32` en Mano e Iluminación Diurna `3.5:1`

- **Estado**: Aceptado
- **Fecha**: 2026-11-28
- **Crates / Módulos afectados**: `crates/devand_core/src/config.rs`, `crates/devand_render/src/{skin,avatar,atlas,pixel_terrain,pixel_masonry,pixel_flora,renderer}.rs`, `shaders/{avatar,common,voxel,water,sky,clouds,post,shadow}.slang`, `crates/tessera_launcher/src/{main,screens}.rs`, `crates/tessera_client/src/{main,ui}.rs`

## Contexto

Aunque `v0.6.0-alpha` introdujo un primer salto hacia pixel art `32×32` y un Explorador articulado, las capturas en GPU real revelaron tres limitaciones arquitectónicas que impedían alcanzar la calidad visual y expresividad objetivo de Tessera:

1. **Personaje por colores de vértice planos y objetos en mano sin texturas PBR reales**:
   - El Explorador dependía únicamente de vértices coloreados sin UV, impidiendo personalización rica o carga de skins estándar `64×64`.
   - Los bloques, compuestos esculpidos, linternas y flora sostenidos en mano usaban cubos coloreados aproximados en lugar de muestrear las texturas reales `32×32` del `Texture2DArray` PBR del mundo, rompiendo la continuidad visual entre lo que el jugador sostiene y lo que coloca.
   - La pose en primera persona requería un agarre verdaderamente ergonómico que funcionara para mano vacía, cubos/compuestos, linterna colgante y flora botánica sin atravesar bloques cercanos ni perder proporciones.
2. **Contraste de iluminación todavía excesivamente oscuro en sombras y relieve normal demasiado agresivo**:
   - Un contraste extremo entre sol y sombra, una curva AgX con potencia >1.0 que aplastaba tonos medios-oscuros y fuerzas Sobel elevadas en `atlas.rs` hacían que el mampuesto pareciera encerrado en líneas negras y las copas de árboles resultaran pesadas y apagadas.
3. **Ausencia de personalización persistente del jugador**:
   - El usuario necesitaba personalizar su Explorador tanto desde el Launcher (antes de entrar) como en partida (Menú Principal y Pausa con vista 3D giratoria), sin perder compatibilidad con archivos `config/settings.ron` existentes ni con skins PNG externas.

## Decisión

1. **Vértice unificado `AvatarVertex` de 52 bytes combinando `uSkinTex` (`64×64`) y el atlas PBR `32×32` en un solo pipeline (`avatar.rs`, `shaders/avatar.slang`, `renderer.rs`)**:
   - Se amplía `AvatarVertex` a exactamente **52 bytes** (`pos: [f32; 3]` @0, `normal: [f32; 3]` @12, `uv: [f32; 2]` @24, `color: [f32; 4]` @32, `tex_layer: f32` @48).
   - Se añade `uSkinTex` en **`binding(6, 0)`** (`Sampler2D`, `64×64` RGBA8 sRGB, `Filter::NEAREST`, `CLAMP_TO_EDGE`), coexistiendo en el mismo descriptor set con `uAlbedoArray` (`binding 1`), `uShadowNear`/`uShadowFar` (`2`/`3`), `uNormalArray` (`4`) y `uMaterialArray` (`5`).
   - El shader `shaders/avatar.slang` despacha limpiamente mediante `tex_layer` sin multiplicar pipelines:
     - `tex_layer >= -0.5`: muestrea el atlas PBR `32×32` real (`uAlbedoArray`/`uNormalArray`/`uMaterialArray`) con normales tangenciales derivadas vía `ddx`/`ddy`, recorte alfa real para sprites botánicos cruzados, *wrap diffuse* para follaje y núcleo emisivo de linterna.
     - `tex_layer == -1.0`: muestrea `uSkinTex` (`64×64` filtrado `NEAREST`) con soporte de capas superpuestas con alfa para el cuerpo, rostro con parpadeo y accesorios del Explorador.
     - `tex_layer == -2.0`: acentos metálicos esculpidos (brújula de bronce, hebillas, asa de hierro forjado).
   - Esta arquitectura unificada conserva automáticamente:
     - Normales 3D arbitrariamente rotadas para cubos y compuestos `SubVoxelGrid::for_block` en mano (idénticos 1:1 a los colocados en el mundo).
     - Inmunidad de recorte en primer plano (`depth 0.0..0.05`) para la mano diagonal ergonómica a `~36°` y sus 4 agarres especializados (mano vacía, bloque/compuesto, linterna colgante con péndulo y flora botánica).
     - Proyección real de sombras en Pass 1 (`avatar_shadow_pipeline` leyendo `location(0) float3 pos` @0 con stride `52`) tanto del personaje como del objeto sostenido.
2. **Sistema dual de personalización `PlayerSkinConfig` (procedural Tessera v2 + PNG `64×64` / `64×32` con respaldo seguro)**:
   - `crates/devand_core/src/config.rs` define `PlayerSkinConfig` (`#[serde(default)]` sobre `GameSettings` para compatibilidad retroactiva total con `settings.ron`): 5 presets curados (`TesseraExplorer`, `BasaltRanger`, `BirchBotanist`, `EmberForger`, `NightNomad`) + `Custom`, `SkinTone` (6), `HairStyle` (5 siluetas 3D esculpidas: `Windswept`, `ShortCrop`, `LongCloak`, `Braided`, `Hooded`), `HairColor` (6), `EyeColor` (6), `OutfitColor` (6), `ScarfColor` (6, incluido `None`), `show_backpack: bool` y `custom_skin_path: String`.
   - `crates/devand_render/src/skin.rs` sintetiza el atlas `64×64` pixel art proceduralmente y carga PNG externos estándar **`64×64`** o heredados **`64×32`** (auto-expandidos en `decode_custom_skin_png`, sintetizando también el parpadeo de ojos), con respaldo inmediato sin fallos al skin procedural si el archivo no existe o es inválido.
   - `TesseraRenderer::update_player_skin(&mut self, skin: &PlayerSkinConfig)` actualiza `uSkinTex` en vivo, impulsando tanto el **Player Skin Studio** del Launcher (`Tab::Skin`, vista previa pixel-portrait `12×16` en vivo) como el **Personalizador de Skin en juego** (Menú Principal y Pausa con **Live 3D Turntable**).
3. **Relación lumínica diurna `3.5:1`, SSS en follaje, AgX limpio `pow 1.0` y relieve normal contenido (`0.35..0.90`)**:
   - Se equilibra la luz solar diurna a una relación natural **`3.5:1`** entre sol cálido neutro (`evalNaturalSunColor` a `0.91 * sunIntensity`) y ambiente hemisférico luminoso azul cielo `(0.34, 0.50, 0.72)` + rebote cálido de tierra `(0.24, 0.21, 0.16)`, acompañado de *wrap diffuse* y translucidez a contraluz (SSS) en follaje, cielo azul nórdico limpio, nubes blanco nieve y tonemapping AgX sin aplastamiento gamma (`pow 1.0`, exposición `1.04`, umbral de Bloom `1.78`), manteniendo **100 % oscuridad absoluta** en cuevas selladas (`skyLight == 0`).
   - Los 3 módulos de pixel art (`pixel_terrain.rs`, `pixel_masonry.rs`, `pixel_flora.rs`) adoptan paletas más luminosas y serenas (copas `avg_luma >= 105`, caliza clara con mortero gris medio de 1 px sin zanjas negras, roble miel y agua aguamarina clara), acopladas a un presupuesto suave de normales Sobel en `atlas.rs` (`0.35..0.90`) que elimina el ruido de relieve artificial.

## Alternativas consideradas

1. **Duplicar un segundo pipeline `VoxelVertex` rotado exclusivamente para bloques en mano**:
   - *Ventajas*: reutilizaría directamente `shaders/voxel.slang` sin añadir UV ni `tex_layer` a `AvatarVertex`.
   - *Motivo de descarte*: `VoxelVertex` empaqueta normales alineadas a ejes cardinales (±X/±Y/±Z), lo que impide rotar limpiamente cubos, compuestos y linternas siguiendo la muñeca y el balanceo en 1ra/3ra persona; además obligaría a mantener dos pipelines distintos para profundidad de primer plano (`0.0..0.05`), recorte alfa de flora y sombras de Pass 1.
2. **Soportar únicamente skins PNG externos sin generador procedural integrado**:
   - *Ventajas*: menos código en `skin.rs`.
   - *Motivo de descarte*: impide ofrecer personalización inmediata con 5 presets, peinados 3D, paletas de ojos/ropa/bufanda y vista previa instantánea desde el primer arranque sin exigir al usuario editar archivos `.png`.
3. **Subir la exposición global en lugar de equilibrar el contraste sol/ambiente (`3.5:1`) y retirar `pow > 1.0` en AgX**:
   - *Ventajas*: ajuste de un solo escalar.
   - *Motivo de descarte*: quemaría los tonos claros (abedul, nubes, caliza, piel) manteniendo las sombras empastadas; equilibrar el cielo hemisférico azul y el SSS en hojas ilumina naturalmente las sombras conservando volumen y detalle en altas luces.

## Consecuencias

- **Positivas**:
  - Continuidad visual exacta `1:1` entre bloques, compuestos esculpidos, linternas y flora colocados en el mundo y sostenidos en la mano ergonómica del jugador, todos con texturas PBR `32×32`, iluminación coherente y sombra propia en 3ra persona.
  - Personalización completa en Launcher y en juego (con Live 3D Turntable) + compatibilidad inmediata con skins PNG `64×64` y `64×32` sin riesgo de fallo.
  - Escenas exteriores serenas, luminosas y legibles (`3.5:1`, normales `0.35..0.90`, AgX `pow 1.0`) conservando el contraste dramático de cuevas selladas completamente oscuras (`skyLight == 0`).
- **Compromisos / Riesgos**:
  - `AvatarVertex` crece de 40 a 52 bytes (+30 % por vértice), totalmente absorbido por el presupuesto actual (`< 5,000` vértices frente a capacidad `12,288`).
  - La ramificación por `tex_layer` en `shaders/avatar.slang` acopla la firma del descriptor set 0 con `uSkinTex` en `binding(6, 0)`, por lo que cualquier futuro shader de entidades con skin deberá respetar ese layout común.
