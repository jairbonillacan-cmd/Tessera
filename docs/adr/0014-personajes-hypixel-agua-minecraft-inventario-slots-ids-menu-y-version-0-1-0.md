# ADR-0014: Personajes estilo Hypixel, Agua estilo Minecraft, Registro Dual de IDs, Inventario por Ranuras, Palos + Hojas Cayendo, Correcciones L1–L6, Menú Propio y Política de Versionado `0.1.0`

- **Estado**: Aceptado
- **Fecha**: 2026-11-29
- **Crates / Módulos afectados**: `crates/devand_core`, `crates/devand_voxel`, `crates/devand_physics`, `crates/devand_audio`, `crates/devand_render`, `crates/tessera_sim`, `crates/tessera_client`, `shaders/{voxel,avatar}.slang`, `scripts/`

---

## Contexto

Tras consolidar la paridad multiplataforma Windows/macOS en `ADR-0013`, surgieron ocho necesidades claras de arquitectura, jugabilidad e identidad de producto:

1. **Disciplina de versionado**: Evitar decenas de etiquetas `-alpha` infladas (`0.9.5-alpha`) y establecer una línea limpia `0.1.0` → `0.1.1 ... 0.1.123`, reservando `0.2.0` únicamente para hitos verdaderamente masivos.
2. **Identificadores duales en cada bloque e ítem**: Soportar tanto ID numérico estable (`#24`) como nombre canónico con espacio de nombres (`tessera:stick`), además de ítems no colocables como bloques (`BlockId::STICK`).
3. **Inventario auténtico por ranuras y barra rápida honesta**: Los huecos sin ítem de la barra rápida (`1–9`) deben permanecer completamente vacíos (sin iconos fantasma ni etiqueta flotante) y el inventario debe ofrecer mochila (`3×9`), barra (`1×9`) y catálogo creativo buscable lado a lado en `Modo Libre`.
4. **Mecánica de agua estilo Minecraft**: Reemplazar los vasos comunicantes presurizados (`ADR-0011`) por un autómata celular clásico y predecible con fuentes permanentes (`8`), propagación horizontal de `7..=1` bloques, cortinas verticales de caída (`WATER_FALLING_BIT`), manantial infinito con dos fuentes adyacentes sobre suelo sólido, búsqueda BFS de caída en 4 pasos, drenaje progresivo al retirar la fuente y arrastre de flora en objetos 3D.
5. **Interacción viva en árboles**: Al talar o romper ramas (`TreePart::Branch` / `BRANCH_CLUSTER`) se sueltan `1..=2` palos (`BlockId::STICK`) y se desprenden láminas de hojas 3D que planean lentamente con vaivén sinusoidal aerodinámico hasta posarse en el suelo.
6. **Seis bugs concretos de iluminación (`L1–L6`)**:
   - **L1**: Árboles y flora sin muestreo real de cielo (`sky_light`), viéndose igual bajo techo o cueva.
   - **L2**: Caras exteriores de bloques compuestos sub-vóxel sin luz celeste del bloque vecino.
   - **L3**: Cáusticas y orilla húmeda falsas fijadas en `y ≈ 16` aplicadas sobre piedra seca.
   - **L4**: Filtrado de luces puntuales a través de muros traseros (`wrap` en caras `ndotl <= 0`).
   - **L5**: Ediciones en altura que no marcaban sucios los sub-chunks inferiores de la columna vertical.
   - **L6**: Saltos bruscos en `player_sky_light` y falta de sombreado celeste en `DroppedItem`.
7. **Personajes 3D estilo Hypixel / Hytale**: Elevar la expresividad anatómica del Explorador manteniendo intacto el contrato de vértice Vulkan de `52` bytes y la restricción de cueva oscura (`color.a <= 0.0` sin antorcha).
8. **Menú principal propio inspirado en Hytale**: Diseño original de Tessera con navegación limpia, tarjetas visuales de mundos, tarjetas ilustradas de modo (`Historia` vs `Modo Libre`), personalizador con vista 3D en vivo tanto en `Inicio` como en `Mi Explorador`, y **exclusión estricta** de secciones inexistentes (`Mods`, `Minijuegos`, `Servidores`, `Tienda`, `Discord`, `Gamepad`).

---

## Decisión

### 1. Política de Versionado `0.1.0` (`devand_core`)
- `ENGINE_VERSION` queda fijado en `"0.1.0"` (sin sufijo `-alpha`) junto con los empaquetadores `scripts/create_windows_app.ps1` y `scripts/create_macos_app.sh`.
- Cada lanzamiento incremental normal avanza el parche (`0.1.1`, `0.1.2`, ...), reservando `0.2.0` para saltos mayores de arquitectura.

### 2. Registro Dual de IDs y `Palo de Madera` (`devand_voxel::block`)
- Cada entrada `BlockDef` incorpora `string_id: &'static str` (`"tessera:stick"`, `"tessera:amber_lantern"`, `"tessera:grass"`, etc.) y `placeable: bool`.
- Se añade `BlockId::STICK = Self(24)` (`MAX_ID = 24`, no colocable `placeable: false`, material `SoundMaterial::Wood`) con su propio icono `64×64` diagonal en `block_icons.rs` y geometría 3D orgánica `push_sculpted_stick` para tercera persona, vista en primera persona y objeto físico `DroppedItem`.
- Se exponen `numeric_id()`, `string_id()`, `format_id_badge()`, `is_placeable()`, `from_numeric_id()` y `parse_id_or_name()` usados en `/give`, `/setblock`, inventario creativo y telemetría `F3`.

### 3. Inventario Real por Ranuras y Barra Vacía sin Pertenencias (`world_meta`, `tessera_sim`, `tessera_client`)
- `WorldMeta` persiste `hotbar_slots: Vec<Option<(String, u32)>>`, `backpack_slots: Vec<Option<(String, u32)>>` y `inventory_initialized: bool`.
- `TesseraSim` gestiona `hotbar: [Option<ItemStack>; 9]` y `backpack: [Option<ItemStack>; 27]` con inicio limpio `100%` vacío en `Modo Historia`, fusión en pilas hasta `64`, soporte de `/give <id|tessera:name> [cantidad]` y bloqueo de colocación cuando `!block.is_placeable()`.
- En `tessera_client`, una ranura vacía (`None`) no dibuja icono fantasma, oculta la etiqueta flotante sobre la hotbar y muestra la mano vacía de 5 dedos en primera persona. Pulsar `E` abre el contenedor `3×9` `Inventario` + `1×9` `Hotbar`, añadiendo a la derecha el panel `Creativo` con buscador por nombre/ID cuando el mundo está en `Modo Libre`.

### 4. Agua Auténtica Estilo Minecraft (`devand_voxel::{fluid,mesher,world}`, `tessera_sim`, `devand_physics`)
- Estados discretos en `fluid`: `WATER_EMPTY = 0`, flujo horizontal `WATER_FLOW_MIN = 1 ..= WATER_FLOW_MAX = 7`, fuente permanente `WATER_SOURCE = 8` y cortina vertical `WATER_FALLING_BIT = 0x80` (`MIN_WATER_SLOPE_SEARCH_DIST = 4`). Las cargas Zstd heredadas (`9..=80`) se normalizan a `WATER_SOURCE`.
- `compute_target_water_state` preserva fuentes permanentes, genera **manantial infinito** (`>= 2` fuentes cardinales sobre bloque sólido o fuente), calcula la ruta más corta de caída mediante BFS de 4 pasos (`shortest_drop_dir_mask`), reduce progresivamente (`-1`) el flujo hasta secarse (`0`) al quitar la fuente y lava bloques `is_flora()` hacia `washed_flora` para convertirlos en `DroppedItem`.

### 5. Ramas de Árbol con Palos y Hojas Planeando (`devand_voxel::flora`, `tessera_sim`, `devand_render::chips`)
- Se añade clasificación `TreePart::{Trunk, Branch, Foliage}` por sub-vóxel con prioridad `Trunk > Branch > Foliage`.
- Romper `TreePart::Branch` o `BlockId::BRANCH_CLUSTER` suelta `1..=2` `BlockId::STICK` y emite `FallingLeafEvent`s.
- `BreakChipSystem` (`devand_render/src/chips.rs`) introduce láminas planas `flutter_leaf` (`1.50×0.16×1.22`) que descienden con velocidad terminal lenta (`-1.12 m/s`), deriva sinusoidal y alabeo aerodinámico hasta posarse planas sobre terreno o flotar en la superficie del agua.

### 6. Correcciones de Iluminación L1–L6 (`world.rs`, `mesher.rs`, `renderer.rs`, `avatar.rs`, `shaders/{voxel,avatar}.slang`)
- **L1**: Muestreo real de `sky_light` en vegetación e instancias de árboles (`build_tree_bucket_mesh_with_sky` con caché local en pila `[u8; 216]` y actualización en `refresh_sky_around`).
- **L2**: Propagación de `face_sky: [u8; 6]` por cara externa en `mesh_subvoxel_block`.
- **L3**: Bits reales de adyacencia acuática en `VoxelVertex` (bit `28` sumergido, bit `29` orilla húmeda) reemplazando los umbrales fijos `y ≈ 16` en `shaders/voxel.slang`.
- **L4**: Corte estricto de luz puntual sobre normales traseras (`ndotl <= 0.0`) en `voxel.slang` y `avatar.slang`.
- **L5**: `mark_lower_column_dirty` al cambiar la opacidad de un bloque en `set_block`, `set_micro_voxel` o `clear_micro_block`.
- **L6**: Suavizado exponencial (`8.5 Hz`) de `player_sky_light` en `TesseraRenderer` e incrustación de `DroppedItemVisual::sky_light` (`0..=15`) en `AvatarVertex::tex_layer` manteniendo `52` bytes exactos.

### 7. Personajes 3D Estilo Hypixel / Hytale (`devand_core::config`, `devand_render::avatar`)
- Nuevas enumeraciones `FacialHairStyle` (`None`, `Stubble`, `Mustache`, `Handlebar`, `AdventurerBeard`) y `HeadgearStyle` (`None`, `ForeheadGoggles`, `Eyeglasses`, `BrassMonocle`, `GogglesAndMonocle`, `ExplorerBandana`) junto con `SkinPreset::from_cli_slug`.
- `build_animated_avatar` (`AVATAR_MAX_VERTICES = 24_576`) esculpe nariz 3D, orejas con concha, ojos en 4 capas (esclerótica, iris pigmentado por `eye_rgb`, pupila y destello especular no emisivo `alpha <= 0.0` respetando el parpadeo `HEAD_BLINK_FACE`), cejas gruesas articuladas por expresión, barbas/bigotes 3D teñidos por `hair_rgb`, antiparras metálicas en la frente y monóculo de latón/zafiro, manto de hombros, faldones de cintura, manos de 3ª persona con **4 dedos individuales + pulgar oponible**, rodilleras doradas en 3D y botas con suela dentada apoyadas exactamente en `y = 0.0`.

### 8. Menú Principal Propio Inspirado en Hytale (`tessera_client/src/{ui,skin_studio,brand,main}.rs`)
- Navegación honesta 100% conectada a sistemas reales de Tessera (`INICIO`, `MUNDOS`, `CREAR MUNDO`, `MI EXPLORADOR`, `AJUSTES`, `SALIR`), con eliminación explícita de apartados inexistentes (`Mods`, `Minijuegos`, `Servidores`, `Tienda`, `Discord`, `Gamepad`).
- Barra superior compartida con emblema Tessera y píldora de perfil del explorador; pantalla `Inicio` con el personaje 3D vivo en el claro soleado rotando con el ratón; cuadrícula `Mundos` con ilustraciones procedurales por semilla/modo; `Crear Mundo` con tarjetas comparativas `HISTORIA` y `MODO LIBRE`; `Mi Explorador` (estrictamente solo en `MainMenu`) con carril de categorías y paleta circular; y `Ajustes` en filas de dos columnas (`GENERAL`, `GRÁFICOS`, `ATMÓSFERA`, `SONIDO`, `CONTROLES`).

---

## Consecuencias

- **Positivas**: Identidad visual cohesionada (`0.1.0`), personaje reconocible y expresivo en menú e *in-game*, iluminación físicamente coherente en cuevas/bajo techos/orillas secas, mecánicas familiares de Minecraft en agua/ramas/inventario y base limpia para iterar parches `0.1.1+`.
- **Compromisos**: El búfer máximo de vértices de avatar pasa de `12,288` a `24,576` (`~1.25 MB` en vértices) y los mundos previos con agua presurizada adoptan nivel de fuente estable `8` al cargarse.
