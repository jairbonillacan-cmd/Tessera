# ADR-0003: Pixel Art PBR `32×32` Modular, Iluminación Diurna Natural y Nubes Volumétricas sin Rejilla

- **Estado**: Aceptado
- **Fecha**: 2026-11-28
- **Crates / Módulos afectados**: `crates/devand_render/src/{atlas,pixel_terrain,pixel_masonry,pixel_flora,clouds,chips,renderer}.rs`, `shaders/{common,voxel,water,sky,clouds,post,shadow,avatar}.slang`, `crates/devand_voxel/src/mesher.rs`

## Contexto

A medida que el renderizador HDR 16F + 4× MSAA de Tessera maduró (`v0.2.0-alpha`–`v0.5.0-alpha`), la inspección visual en GPU real (AMD RX 9060 XT) y el feedback directo de juego pusieron en evidencia cinco problemas visuales concretos:
1. **Nubes con patrón de rejilla («waffle»)**: renderizar celdas sin fusionar con `CullModeFlags::NONE`, transparencia alfa y `depth_write = false` creaba líneas oscuras de sobredibujo en cada celda.
2. **Fugas de luz solar en cuevas profundas (`Y = -287`)**: al calcular `LocalSkyField`, los chunks subterráneos aún no cargados por encima del jugador se evaluaban como aire, filtrando franjas de luz solar `1.0` dentro de cavernas selladas, mientras el objeto en mano y las partículas de ruptura permanecían iluminados en la oscuridad.
3. **Monolito de texturas procedurales con ruido pixelado**: un único archivo `atlas.rs` mezclaba terreno, mampostería y flora, dificultando iterar cada familia artística con cohesión de pixel art artesanal `32×32`.
4. **Iluminación percibida como «falsa y muy intensa»**: una temperatura solar demasiado naranja/melocotón durante el día, exposición `1.16`, saturación `1.15`, umbral de bloom permisivo, Ground-Bounce GI demasiado fuerte y reflejos especulares excesivos en materiales secos hacían que la corteza de abedul, la piedra, el césped y el rostro del personaje se blanquearan o brillaran como plástico.
5. **Partículas de ruptura de color plano**: los fragmentos al romper bloques carecían de textura del atlas y no respondían a la luz real del entorno.

## Decisión

1. **Arquitectura modular de pixel art PBR `32×32` en 3 módulos especializados**:
   - Todas las capas del `Texture2DArray` (`TILE_SIZE = 32`, 20 capas × 3 canales: Albedo sRGB, Normal tangencial derivada de altura por filtro Sobel y mapa Roughness/Metallic/AO/Emissive con 6 niveles mip) se reparten en tres módulos independientes con el mismo contrato `render_tile(tile: u8) -> Option<Vec<([u8; 4], f32, f32, f32, f32, f32)>>`:
     - `crates/devand_render/src/pixel_terrain.rs`: terreno y agua (`GRASS_TOP`, `GRASS_SIDE`, `DIRT`, `FOREST_PATH`, `WATER`).
     - `crates/devand_render/src/pixel_masonry.rs`: piedra, madera y linternas (`STONE`, `MOSSY_STONE`, `WOOD_SIDE`, `WOOD_TOP`, `BRANCH_BARK`, `AMBER_LANTERN`).
     - `crates/devand_render/src/pixel_flora.rs`: follaje, corteza de abedul y sprites botánicos con recorte alfa limpio (`LEAF_*`, `PINE_NEEDLES`, `BIRCH_BARK`, `GRASS_TUFT`, `WOODLAND_FERN`, `BLUEBELL_CLUSTER`, `FOREST_MUSHROOM`).
   - `crates/devand_render/src/atlas.rs` orquesta los tres módulos, verifica cobertura del 100 % de `0..tiles::TILE_COUNT` (`1024` téxeles por capa) y aplica `normal_strength_for_tile` equilibrado para preservar el trazo limpio del pixel art sin líneas plásticas.
2. **Iluminación diurna natural y calibración física de materiales (`shaders/{common,voxel,sky,clouds,post,avatar}.slang`)**:
   - **Balance de blanco natural**: a elevaciones diurnas normales (`sunDir.y > 0.25`), el sol emite blanco cálido neutro `(1.00, 0.96, 0.90)` y la neblina de horizonte evita lavados rosados; el dorado/ámbar intenso se reserva estrictamente para amaneceres y atardeceres reales (`sunDir.y < 0.22`).
   - **Exposición y Bloom selectivo**: exposición postproceso calibrada a `0.94`, curva AgX Punchy moderada (`pow 1.07`, saturación `1.05`) y umbral de Bloom elevado (`~1.75`) con menor intensidad global (~45 % menos) para que solo brillen fuentes HDR auténticas (disco solar y núcleos de llama), nunca piedra, hierba ni halos lechosos gigantes.
   - **Materiales mate reales y luz de linterna creíble**: reducción del especular indirecto sobre dieléctricos rugosos (`roughness > 0.65`), Ground-Bounce GI rebajado ~50 % para sombras frescas y naturales, y linternas calibradas a ámbar vela `(1.0, 0.72, 0.42)` con decaimiento físico suave.
3. **Cuevas selladas estrictamente oscuras (`sky_light == 0.0`) y degradado suave en voladizos**:
   - En `crates/devand_voxel/src/mesher.rs`, cualquier bloque o chunk no cargado con `y < FLAT_TERRAIN_SURFACE_Y` (`16`) se trata obligatoriamente como **roca opaca** durante el cálculo de `LocalSkyField`, garantizando `sky_light == 0.0` en cuevas selladas como `Y = -287`.
   - Cerca de la superficie (`y >= 16`) la propagación aplica atenuación direccional `-1`/bloque bajo voladizos y arcos y `-2`/bloque hacia interiores cerrados.
   - `VoxelWorld::sample_sky_light_at` alimenta al renderizador (`playerSkyLight`) para oscurecer tanto el personaje/objeto en mano como las partículas de ruptura bajo tierra.
4. **Partículas de ruptura texturizadas PBR `32×32` e iluminadas (`crates/devand_render/src/chips.rs`)**:
   - `BreakChipEvent` transporta `tile_idx` y `sky_light` reales del bloque destruido; las partículas muestrean el atlas `32×32` y la luz local (quedando invisibles en oscuridad absoluta sin antorchas/linternas) y avanzan solo con `world_elapsed`.
   - Los orbes ambientales flotantes de prueba (`show_orbs`) permanecen desactivados por defecto.
5. **Nubes volumétricas en 3 capas con 2D Greedy Merging y `depth_write` (`crates/devand_render/src/clouds.rs`, `shaders/clouds.slang`)**:
   - Fusión greedy 2D por nivel de altura en caras superiores/inferiores y run-length en paredes laterales (63–69 % menos quads), renderizadas como cuerpo sólido (`alpha = 1.0`, `depth_write_enable = true`, `CullModeFlags::BACK`) con desvanecimiento suave en horizonte y al atravesarlas hacia la niebla volumétrica interior.
   - Tres capas sincronizadas 1:1 entre geometría CPU, sombras proyectadas y niebla: Baja (`Y 112..126`), Media (`Y 212..246`) y Alta (`Y 360..378`), acompañadas de CSM con frustum culling ortográfico ajustado (`24 m` cercana / `148 m` lejana).

## Alternativas consideradas

1. **Texturas PNG externas creadas a mano en disco**:
   - *Ventajas*: edición directa en herramientas de pintura pixel art.
   - *Motivo de descarte*: exige sincronizar 60 archivos PNG (albedo, normal y ORM por capa) y complica la distribución binaria; el pipeline modular de 3 módulos Rust versiona cada píxel en código revisable, genera mapas normales/mipmaps coherentes al arrancar y mantiene el repositorio ligero.
2. **Nubes por raymarching volumétrico 3D en fragment shader**:
   - *Ventajas*: formas orgánicas continuas.
   - *Motivo de descarte*: alto coste GPU en 4× MSAA y menor armonía estética con el estilo voxel esculpido de Tessera; las mallas greedy-merged con `depth_write` y sombras sincronizadas mantienen el lenguaje geométrico del juego a una fracción del coste.
3. **Usar `ambient` mínimo elevado en cuevas para que el jugador siempre vea**:
   - *Ventajas*: evita oscuridad total sin fuente de luz.
   - *Motivo de descarte*: rompe la atmósfera de supervivencia y quita propósito a las linternas de ámbar (`AMBER_LANTERN` / `LANTERN_POST`); la decisión es oscuridad real en cuevas cerradas compensada por fuentes de luz dinámicas cálidas.

## Consecuencias

- **Positivas**:
  - Desaparición definitiva del artefacto waffle en nubes y de las fugas de luz solar en cuevas selladas (`Y = -287` verificado por test unitario y captura GPU).
  - Paleta diurna natural, legible y descansada a la vista donde destacan las texturas pixel art `32×32` y los volúmenes arquitectónicos.
  - Tres módulos artísticos aislados permiten iterar terreno, mampostería y flora en paralelo sin conflictos de archivo.
- **Compromisos / Riesgos**:
  - Cualquier cambio en `shaders/common.slang` exige recompilar todos los `.spv` dependientes (`sky`, `voxel`, `water`, `clouds`, `post`, `shadow`, `avatar`); mitigado con comprobación de timestamps en `compile_slang_to_spirv` y en el script de macOS.
