# Changelog — Tessera

Historial oficial de cambios de **Tessera** y **Devand Engine** (`devand.net`).  
Consulta las notas desde **Novedades** en Tessera Launcher o abre el [historial web](docs/changelog.html) para filtrar por categoría.

---

## [v0.1.0] — 2026-11-29 *(Integrada · Personajes estilo Hypixel, Agua estilo Minecraft, Inventario por Ranuras, IDs Duales, Palos/Hojas, Luces L1–L6 y Menú Propio)*

> **Enfoque de la versión:** Reinicio limpio de versionado a `0.1.0` (incrementos por parche `0.1.1`, `0.1.2`... hasta el hito mayor `0.2.0`), exploradores 3D con rasgos estilizados tipo Hypixel/Hytale, corrección de 6 bugs de iluminación (`L1–L6`), simulación de agua estilo Minecraft, IDs numéricos y `tessera:...`, inventario por ranuras con barra vacía si no posees el ítem, caída de palos + hojas planeando al romper ramas y un menú principal propio inspirado en Hytale.

### Versionado `0.1.0` & Registro Dual de Ítems
- **Semver `0.1.0` (`devand_core`, `scripts/`)**: restablecido `ENGINE_VERSION = "0.1.0"` eliminando sufijos `-alpha`; actualizados los instaladores de Windows y macOS.
- **IDs numéricos + nominales y `Palo de Madera` (`#24 · tessera:stick`) (`devand_voxel`, `devand_audio`, `block_icons.rs`)**: cada bloque/ítem define `string_id` (`tessera:...`) y `placeable`, junto con `format_id_badge()` y `parse_id_or_name()` para `/give`, `/setblock`, `F3` e inventario.

### Inventario Real por Ranuras & Ramas con Palos y Hojas Planeando
- **Ranuras `3×9` + `1×9` y barra vacía al iniciar en `Historia` (`world_meta`, `tessera_sim`, `inventory.rs`)**: los espacios vacíos muestran únicamente el marco numérico sin iconos fantasma ni mano ocupada; `E` abre el inventario junto al buscador creativo completo en `Modo Libre`.
- **Ramas, palos `3D` y hojas aerodinámicas (`flora.rs`, `chips.rs`, `avatar.rs`, `sim.rs`)**: romper ramas (`TreePart::Branch` / `BRANCH_CLUSTER`) arroja `1..=2` `BlockId::STICK` y desprende láminas de hojas que planean con viento sinusoidal hasta reposar en el suelo o flotar en el agua.

### Agua Estilo Minecraft & Correcciones de Iluminación (`L1–L6`)
- **Autómata celular estilo Minecraft (`devand_voxel::{fluid,mesher,world}`, `tessera_sim`)**: fuentes permanentes (`8`), propagación `7..=1`, cortinas verticales, manantial infinito `2× fuentes` sobre suelo sólido, búsqueda BFS de caída a 4 pasos, drenaje progresivo y arrastre de flora.
- **Iluminación limpia `L1–L6` (`world.rs`, `mesher.rs`, `renderer.rs`, `shaders/{voxel,avatar}.slang`)**: luz celeste real en árboles/flora (`L1`), luz vecina por cara en sub-vóxeles (`L2`), cáusticas y orilla ligadas a adyacencia real de agua (`L3`), bloqueo de luces puntuales en caras traseras (`L4`), marcado de chunks inferiores (`L5`) y suavizado de cielo en jugador y `DroppedItem` (`L6`).

### Personajes Estilo Hypixel & Menú Propio Inspirado en Hytale
- **Esculpido 3D expresivo (`devand_core::config`, `devand_render::avatar`)**: nariz, orejas, ojos multicapa (`sclera/iris/pupila/destello`), cejas, `FacialHairStyle` (barbas y bigotes 3D), `HeadgearStyle` (antiparras de latón, monóculo azul, gafas y pañoleta), manos 3D de 5 dedos, rodilleras doradas y botas apoyadas en `y = 0.0`.
- **Menú principal propio (`tessera_client/src/{ui,skin_studio,brand,main}.rs`)**: `Inicio` con explorador 3D en el claro soleado, `Mundos` con tarjetas ilustradas, `Crear Mundo` (`HISTORIA` vs `MODO LIBRE`), `Mi Explorador` (solo desde el menú principal) con carril de categorías y `Ajustes` en dos columnas con solo funciones reales, además del nuevo `ADR-0014`.

---

## [v0.9.5-alpha] — 2026-11-29 *(Integrada · Paridad Integral Windows/macOS, Escala de Renderizado HDR, Grietas 3D Voronoi y Objetos Físicos 3D)*

> **Enfoque de la versión:** Adaptación completa a Windows de las mejoras de rendimiento, gameplay y entorno incorporadas desde Apple Silicon (`b2ca302`), añadiendo sincronización Vulkan `render_finished` por imagen de swapchain, lanzador GUI nativo sin consola (`Launch Tessera.exe` + `.ico` embebido), soporte de *Precision Touchpad*, `Render Scale`, grietas 3D Voronoi, ítems físicos 3D en el suelo (`Q`/`Ctrl+Q`) y `ADR-0013`.

### Motor Vulkan 1.3/1.4 & Rendimiento Multiplataforma
- **Sincronización Swapchain `FRAMES_IN_FLIGHT = 3` y adaptaciones Windows (`devand_rhi`, `devand_render`)**: semáforos `render_finished` indexados por imagen de swapchain (evitando reutilización a FPS desbloqueados con `>= 3` imágenes sin VSync), `TRANSIENT_ATTACHMENT` acotado a TBDR/macOS, carga fallback de `vulkan-1.dll` + `VK_LAYER_PATH` preservando el registro de ICDs hardware de Windows, subidas GPU por lotes (`new_device_local_batch`) y `Render Scale` HDR desacoplado (`45%–100%`) con umbral de pausa a 30 FPS.

### Experiencia Nativa Windows & Herramientas Autocontenidas
- **Cero ventanas de consola y suite Windows (`tessera_client`, `tessera_launcher`, `dev_env.*`, `scripts/`)**: `windows_subsystem = "windows"` e icono oficial `.ico` embebido en `tessera_client` y `tessera_launcher` (`AttachConsole` cuando se invoca desde terminal y `CREATE_NO_WINDOW` desde el launcher), detección automática de `C:\VoxRust\target`, acumulador fraccional `consume_line_scroll` para *Windows Precision Touchpad*, además de `dev_env.ps1`, `dev_env.bat`, `scripts/compile_shaders.ps1`, `scripts/setup_windows.ps1` y `scripts/create_windows_app.ps1` (`Launch Tessera.exe` + `Jugar Tessera.lnk`).

### Gameplay, Audio & `ADR-0013`
- **Rotura instantánea en `Freeplay`, grietas 3D Voronoi e ítems físicos 3D (`tessera_sim`, `voxel.slang`, `avatar.rs`, `devand_audio`)**: demolición instantánea sin basura en suelo para `Freeplay`, fractura pixel-art `32×32` Voronoi de 10 etapas con chispas `MiningHitSparkEvent` y temblor en `Story`, entidades físicas 3D `DroppedItem` con colisión AABB `0.28 m`, flotabilidad, fusión hasta 64, imán y suelta `Q`/`Ctrl+Q` con Foley `ItemPickup` e `ItemDrop`, HUD `F3` minimalista sin paneles y nuevo `ADR-0013`.

---

## [v0.9.4-alpha] — 2026-11-28 *(Integrada · Atmósfera AAA, AgX Punchy, Valle Topográfico, Santuario Gótico y Motor Musical Adaptativo — 141/141 tests · 11/11 capturas RX 9060 XT)*

> **Enfoque de la versión:** Corrección matricial de AgX y salto atmosférico AAA (`11/11` shaders Slang, `141/141` tests con `-D warnings`, `11/11` capturas `1280×720` Vulkan RX 9060 XT), valle montañoso hasta `y = 50`, Santuario en capilla gótica con cornisas continuas, motor musical procedural adaptativo (`MusicEngine`), reverberación `StereoReverb` en cuevas, `BlockHit`, fauna/agua espacial y `ADR-0012`.

### Postprocesado AgX Punchy & Atmósfera AAA
- **Corrección matricial AgX, curva Punchy CDL y EOTF IEC 61966-2-1 (`shaders/post.slang`)**: corregido el producto transpuesto `mul(val, agxMat)` → `mul(agxMat, val)` y `mul(agxMatInv, val)` eliminando el velo gris-salmón; aplicada curva *AgX Punchy CDL* (`pow (1.24, 1.24, 1.26)` + saturación `1.24`) y conversión exacta por tramos sRGB → lineal.
- **Cielo cerúleo profundo, nubes sin cortes de malla, agua nocturna zafiro y partículas GPU (`shaders/{common,sky,voxel,clouds,water,particles}.slang`, `devand_render`)**: gradiente Rayleigh/Mie cerúleo profundo, nubes 3D desde `y = 94 m` sustituyendo `evalAerialHazeHDR` por `evalPhysicalSkyHDR` en `clouds.slang` (cero triángulos cenitales y disolución suave antes del límite de malla `430/550/620 m`), agua nocturna zafiro profundo con destellos ámbar, crevice AO reforzado, bruma baja de valle, rayos crepusculares y partículas GPU (polen diurno y luciérnagas nocturnas).

### Valle Montañoso & Santuario Gótico
- **Topografía procedural del valle exterior (`flat_world.rs`, `sim.rs`)**: `terrain_surface_y` mantiene intacto el claro inicial (`r <= 28.5 m` en `y = 16`) y eleva el entorno en colinas boscosas, terrazas y crestas calizas hasta `y = 50` (`cy = 0..=1`).
- **Santuario en capilla gótica**: reconstruido con piedra musgosa, vigas de madera, contrafuertes, pórtico, cornisas continuas `STONE_SLAB` sin vigas flotantes y techo a dos aguas escalonado conservando la penumbra interior (`sky_light < 0.35`).

### Motor Musical Adaptativo, Reverberación de Cueva & Foley Vivo
- **Banda sonora polifónica en tiempo real (`devand_audio::music::MusicEngine`)**: 4 instrumentos físicos/armónicos (*FeltPiano*, *WoodlandHarp*, *WarmStrings*, *StarlightCelesta*) y 5 estados medidos — `Menu` (`rms 0.06839 / peak 0.3619`), `Daylight` (`0.07082 / 0.3035`), `Night` (`0.04666 / 0.2366`), `Cave` (`0.02965 / 0.1867`) y `Underwater` (`0.03789 / 0.2007`) — con deslizador *Music Volume* (`default 72%`) en `Settings -> Audio` y flag `--open-audio-settings`.
- **Reverberación espacial, picado progresivo y fauna/agua 3D (`devand_audio`, `tessera_sim`)**: `StereoReverb` Schroeder/FDN modulada por `sky_light` (`ratio = 60.0×` en cámara aislada y `41.4×` extremo-a-extremo en `BlockHit(Stone)`), Foley incremental `SimSoundEvent::BlockHit`, canto de aves 3D diurno, grillos nocturnos y agua corriente espacial (`dry 0.00087` → `calm 0.00678` → `rush 0.01783`, `pan R/L = 35.3×`).
- **Nuevo `ADR-0012` y validación integral**: añadido `docs/adr/0012-atmosfera-aaa-postprocesado-agx-y-motor-musical-adaptativo.md` (enlazado en `docs/adr/README.md`) con **141/141 tests** verdes (`RUSTFLAGS="-D warnings"`), **11/11 shaders Slang** y **11/11 capturas `1280×720` Vulkan RX 9060 XT**.

---

## [v0.9.3-alpha] — 2026-11-28 *(Integrada · Hidrodinámica Celular Conservativa, Presión Hidrostática, Superficie Libre de 4 Esquinas y Flotabilidad — 134/134 tests · RX 9060 XT)*

> **Enfoque de la versión:** Simulación hidrodinámica celular con conservación exacta de masa y presión hidrostática para vasos comunicantes, mallado suave de superficie libre en 4 esquinas con advección y espuma en `water.slang`, vadeo vs nado profundo, flotabilidad de micro-vóxeles según `BlockDef::density` y `ADR-0011`.

### Motor Celular Conservativo & Presión Hidrostática
- **Campo fluido compacto y persistencia Zstd (`devand_voxel::fluid`, `chunk.rs`, `storage.rs`, `world.rs`)**: añadido `fluid: Option<Box<[u8; CHUNK_VOLUME]>>` (cero memoria extra en chunks secos) persistido mediante trailer retrocompatible `b"FLUD"`, con cuantización de masa `0..=80` (`FLUID_MAX_LEVEL = 64` en superficie + hasta `+16` de compresión hidrostática bajo columna para vasos comunicantes y tubos en U).
- **Solver a `20 Hz` con conservación exacta de masa (`tessera_sim`)**: caída gravitatoria (`-Y`), nivelación lateral con tensión superficial (`>= 4/64` en suelo plano seco y drenaje total hasta `0` en pendientes), descompresión ascendente (`+Y`), conservación global exacta (`total_fluid_mass()`), desplazamiento Arquímedes al colocar sólidos dentro del agua y reposo con `0` celdas activas al estabilizarse.

### Superficie Libre de 4 Esquinas & Shader Advectado
- **Mallado suave `2×2` y normales continuas C⁰ por vértice (`mesher.rs`)**: interpolación de alturas en 4 esquinas (`0.08 m..0.88 m`, unión a `1.0 m` bajo agua y labios curvos en cascadas), paredes laterales trapezoidales sin costuras y normales suaves continuas C⁰ calculadas por vértice mediante diferencias centrales `(dh_dx, dh_dz)` sobre las 4 columnas vecinas — todo empaquetado en `VoxelVertex` sin cambiar el layout Vulkan (`uv = flow_vel.xz`, `bits 3..11` en caras `+Y` con centro `0.0` exacto en `7` y capa constante `tiles::WATER = 19.0`, `bits 13..21 = flow_speed`, `bits 28..32 = depth_norm` `1..=15`).
- **Advección de corriente y espuma de encaje traslúcida (`shaders/water.slang`)**: normales suaves continuas C⁰ sin pliegues diagonales por triángulo en rampas y cascadas, advección de ondas y textura a lo largo del flujo, espuma de encaje traslúcida (`totalFoam * 0.68`) en rápidos y cascadas (`flowSpeed`) y opacidad graduada (`0.34..0.52` en charcos someros → `0.48..0.92` en estanques profundos).

### Hidrodinámica del Jugador, Flotabilidad & `ADR-0011`
- **Vadeo en charcos vs nado profundo (`controller.rs`)**: diferenciación entre vadeo somero (`0.04 <= submersion < 0.34`, caminar/saltar *grounded* con arrastre) y nado profundo (`>= 0.34 || eyes_underwater`, flotabilidad Arquímedes + corriente 3D de cascada).
- **Flotabilidad de micro-vóxeles por densidad (`chips.rs`, `main.rs`, `ui.rs`)**: fragmentos guiados por `BlockDef::density` — madera, follaje y flora (`density < 0.95`) flotan y oscilan en `water_surface_y`, mientras piedra y tierra (`density >= 0.95`) se hunden lentamente con arrastre viscoso; añadidos flag CLI `--fluid-demo` y telemetría `Fluid: <n> active` en `F3`.
- **Nuevo `ADR-0011`**: añadido `docs/adr/0011-hidrodinamica-celular-conservacion-de-masa-superficie-libre-y-flotabilidad.md` (enlazado en `docs/adr/README.md`).

---

## [v0.9.2-alpha] — 2026-11-28 *(Integrada · Propiedades y Dureza de Bloques por Datos, Micro-Fragmentos 4×4×4, Colisiones Estrictas y Agua Legible)*

> **Enfoque de la versión:** Propiedades físicas y dureza por datos en los 26 bloques (`MaterialClass` / `BlockDef`), micro-fragmentos `4×4×4` de `5.0–7.8 cm` (y fragmentación por celda real en compuestos), colisiones estrictas anti-solapamiento con bloqueo de *uncrouch* bajo losas, agua claramente visible en ángulos picados (`alpha 0.48..=0.92`) y `ADR-0010`.

### Propiedades y Dureza de Bloques por Datos
- **Catálogo físico unificado (`devand_voxel::block::MaterialClass` y `BlockDef`)**: añadidos en los 26 bloques de `BLOCK_DEFS` los campos `material` (`Air`, `Turf`, `Soil`, `Wood`, `Stone`, `Masonry`, `Foliage`, `Flora`, `Lantern`, `Fluid`), `hardness_secs`, `density`, `friction`, `restitution`, `shatter_res`, `breakable` y `replaceable`.
- **Tiempos de ruptura diferenciados y feedback visual (`ui.rs`)**: dureza real en `Story` (`1.0×`, desde flora `0.06 s–0.12 s` y tierra `0.34 s` hasta piedra `1.12 s`, pilar `1.24 s` y poste de linterna `1.30 s`) y ritmo ágil en `Freeplay` (`0.32×`), con anillo minimalista de progreso en retícula para ambos modos y lectura `[Material · Xs]` en el panel `F3`.

### Micro-Fragmentos `4×4×4` & Descomposición de Compuestos
- **Grilla `4×4×4 = 64` micro-vóxeles y buffer ampliado (`devand_render::chips::BreakChipSystem`)**: `MAX_ACTIVE_CHIPS` ampliado de `512` a `1536`; los bloques `1 m` se fragmentan en 64 micro-vóxeles de `5.0–7.8 cm` (`half_size = 0.025..0.039 m`, `uv_span = 0.25`) con textura exacta por cara y sub-tile `32×32`.
- **Fragmentación real por celda en `SubVoxelGrid` y física por material**: los bloques esculpidos se descomponen desde sus celdas ocupadas respetando material y emisión por celda (p. ej. `LANTERN_POST` lanza fragmentos de piedra, madera y ámbar brillante), con rebote según `restitution` de cada material y gravedad aligerada (`0.72×`) en follaje.

### Colisiones Estrictas & Anti-Solapamiento
- **Bloqueo anti-solapamiento en compuestos y micro-vóxeles (`devand_physics`, `tessera_sim`)**: corregido el bug que permitía colocar compuestos esculpidos (`CARVED_PILLAR`, `LANTERN_POST`, `STONE_SLAB`, `TIMBER_BEAM`, `MOSSY_PLINTH`, `BRANCH_CLUSTER`) y micro-vóxeles sobre el cuerpo del jugador mediante `BlockId::collect_world_colliders` + `PlayerController::can_place_colliders` con margen de piel de `2 mm` (`would_aabbs_overlap_entity`).
- **Reglas de reemplazo, *uncrouch* y fricción por material**: protección contra sobrescritura de bloques no reemplazables (permitiendo reemplazar `WATER`), chequeo contra troncos de árboles, bloqueo de levantarse (`uncrouch`) bajo losas de `1.50 m`, `resolve_penetration` y fricción superficial según el material pisado.

### Visibilidad del Agua & `ADR-0010`
- **Agua legible desde ángulos picados (`devand_voxel::mesher`, `shaders/water.slang`)**: emisión de caras laterales e inferiores de agua adyacente a aire/sub-vóxeles (`y_top = 0.86` o `1.0`), desplazamiento Gerstner acotado a caras superiores, doble contraste normal capilar + atlas `WATER`, pigmentos turquesa-cerúleo (`shallowBedDay`/`deepColDay`), Fresnel `0.11 + 0.89*(1-ndotv)^3.8` y rango `alpha` `0.48..=0.92` preservando claridad subacuática.
- **Nuevo `ADR-0010`**: añadido `docs/adr/0010-propiedades-dureza-de-bloques-micro-fragmentos-colisiones-y-agua.md` (enlazado en `docs/adr/README.md`).

---

## [v0.9.1-alpha] — 2026-11-28 *(Integrada · Rediseño Anatómico de Personaje 3D, Mano de 5 Dedos en 1ª Persona y Sombreado Limpio de Viewmodel)*

> **Enfoque de la versión:** Rediseño anatómico integral del personaje en 3ª persona y la mano en 1ª persona (5 dedos articulados, rostro `8×8` limpio sin ruido de ajedrez, postura *contrapposto*, faldón/orejas/cejas/gafas 3D), eliminación al 100 % de bandas dentadas de sombra en el viewmodel, soporte de mano vacía real en `Story`/`Freeplay` y `ADR-0009`.

### Mano Anatómica de 5 Dedos en 1ª Persona & Sombreado de Viewmodel
- **Mano esculpida de 5 dedos y 4 agarres limpios (`avatar.rs`)**: brazalete corto de cuero 3D con remache de bronce, palma cálida en `GLOVE_PALM` con `TINT_MATTE`, **4 dedos individuales de 2 falanges** y pulgar oponible, con 4 agarres calibrados sin penetración en bloques/compuestos, sin oclusión del cristal del Farol Ámbar y sin flotación en flora botánica.
- **Cero bandas de sombra en viewmodel (`renderer.rs`, `shaders/avatar.slang`)**: incorporado *push constant* `ChunkPush` (`isFirstPerson`) con `fp_viewport.max_depth = 0.02`, muestreo suave de `geomShadow` en la posición del jugador, difusión *half-Lambert* suave y relleno sutil desde cámara para leer cada falange y oreja 3D manteniendo cuevas cerradas en negro absoluto.
- **Mano vacía real en `Story` y `Freeplay` (`inventory.rs`, `main.rs`)**: `InventoryState::effective_held_block` muestra la mano desnuda cuando el slot está vacío o agotado en `Story`, clic derecho en ranuras de la hotbar dentro del Inventario las vacía (`BlockId::AIR`), y soporte CLI `--hold-block air|empty`.

### Rediseño de Skin `64×64` & Personaje 3D en 3ª Persona
- **Rostro `8×8` limpio, manos cálidas y adiós al dithering de ajedrez (`skin.rs`)**: eliminados la mancha marrón bajo los ojos, los píxeles de gafas sobre `HEAD_FRONT` y el ruido `% 2`/`% 3` en pelo, bufanda y mochila; manos descubiertas en tono piel cálido con brazalete corto de cuero e iris visible en `EyeStyle::Determined`.
- **Postura *contrapposto* y volúmenes 3D (`avatar.rs`, `skin_studio.rs`)**: postura relajada en reposo con suelas exactas en `y = 0.0`, faldón/cinturón 3D en cadera con hebilla de bronce cerrando el hueco torso-piernas, vueltas 3D de bota, orejas y cejas 3D, gafas 3D delgadas (`0.011 m`), `HairStyle::Spiky` en 7 mechones biselados en capas y vista inicial 3/4 (`turntable_yaw = 0.24`) en el Skin Studio.
- **Nuevo `ADR-0009`**: añadido `docs/adr/0009-rediseno-anatomico-personaje-y-mano-primera-persona.md` (enlazado en `docs/adr/README.md`).

---

## [v0.9.0-alpha] — 2026-11-28 *(Integrada · GUI Minimalista, Modos Historia y Freeplay, Fragmentación en Sub-Vóxeles Texturizados, Agua Celular, Árboles Botánicos y Optimización del Motor)*

> **Enfoque de la versión:** Interfaz minimalista en obsidiana ahumada con Skin Studio exclusivo del Menú Principal, modos de juego `Story` (supervivencia) y `Freeplay` (creativo con doble `Space`), destrucción en `3×3×3` sub-vóxeles texturizados con rebote, agua celular con olas Gerstner, árboles botánicos rediseñados, nubes de 5 niveles, optimizaciones profundas CPU/GPU y `ADR-0008`.

### GUI Minimalista & Skin Studio Exclusivo del Menú Principal
- **Limpieza radical anti-slop (`ui_theme.rs`, `inventory.rs`, `chat.rs`, `skin_studio.rs`, `ui.rs`)**: paneles en obsidiana ahumada redondeados a `6 px`, divisores sutiles de `1 px` sin adornos geométricos sobrantes, Menú Principal despejado con selector `Story | Freeplay` (sin subtítulos ni logos redundantes), Inventario compacto de 9 columnas solo con iconos 3D reales alineado 1:1 con la barra rápida, y HUD sin marcas de agua fijas con desvanecimiento automático de la etiqueta del ítem.
- **Skin Studio centralizado**: eliminado del **Tessera Launcher** y del **Menú de Pausa**, manteniéndolo exclusivamente en el **Menú Principal** (`ClientUiState::is_skin_studio_open()`).

### Modos `Story` (Supervivencia) vs `Freeplay` (Creativo) & Doble Espacio
- **Soporte completo de `GameMode::Story | Freeplay` (`devand_core`, `tessera_sim`, `controller.rs`)**: persistido en `WorldMeta` y `GameSettings` con comando `/gamemode`.
- **Freeplay (Creativo)**: vuelo activado/desactivado con doble pulsación de `Space` (`0.32 s`), aterrizaje suave automático al tocar suelo, rotura instantánea y colocación infinita.
- **Story (Supervivencia)**: vuelo bloqueado, minado progresivo por dureza (`0.06 s–0.80 s`) con arco indicador en mira, inventario finito con stacks acumulables al picar, daño por caída (`> 12 m/s`), oxígeno bajo el agua (`12 s`) con ahogamiento y reaparición.

### Fragmentación `3×3×3`, Agua Celular & Árboles Botánicos
- **Destrucción en `3×3×3` sub-vóxeles texturizados (`chips.rs`, `sim.rs`, `renderer.rs`)**: cada bloque roto se fragmenta en hasta 27 mini-vóxeles que heredan las 6 caras reales del atlas PBR (`face_tiles: [u8; 6]`), caen con gravedad `-18.5 m/s²` y rebotan físicamente (`0.36` de restitución) sobre `floor_y`.
- **Agua celular, corrientes y olas Gerstner (`world.rs`, `water.slang`, `voxel.slang`, `pixel_terrain.rs`)**: `VoxelWorld::step_water_flow` (caída vertical + expansión horizontal acotada `<= 3` bloques) y `sample_water_current` empujando suavemente al nadador; olas Gerstner de 4 armónicos, reflejos modulados por mapa de sombras y copas de árboles, cáusticas submarinas de doble capa y macro-variación natural en terreno.
- **Árboles botánicos rediseñados (`flora.rs`)**: copas horizontales (`ry = 0.54 * rx`), troncos en S con contrafuertes, abedules gemelos, coníferas con huecos de luz naturales y arces dorados en lugar de palos muertos.

### Cielo/Nubes de 5 Niveles, Rendimiento & `ADR-0008`
- **Nubes volumétricas de 5 niveles y cielo enriquecido (`clouds.rs`, `clouds.slang`, `sky.slang`)**: generación *domain-warped 3-octave billow FBM* en 5 alturas con oclusión de grietas y dispersión Henyey-Greenstein doble, junto a un gradiente Rayleigh/Mie más rico.
- **Optimización CPU + GPU (`renderer.rs`, `mesher.rs`)**: regiones espaciales `32×32 m` (`PropRegionMesh`) con frustum culling en sombras y render principal, ordenamiento *front-to-back* para Early-Z en chunks opacos, caché *thread-local* `MesherScratch` y eliminación de `vkDeviceWaitIdle` al pintar skins.
- **Nuevo `ADR-0008`**: añadido `docs/adr/0008-minimalismo-ui-modos-historia-freeplay-agua-y-rendimiento.md` (enlazado en `docs/adr/README.md`).

---

## [v0.8.0-alpha] — 2026-11-28 *(Integrada · GUI Artesanal Tessera v2, Iconos Voxel 3D Isométricos & Skin Studio Píxel a Píxel 64×64 — 104/104 tests · RX 9060 XT)*

> **Enfoque de la versión:** Rediseño integral de la interfaz en juego con tipografía IBM Plex embebida, widgets artesanales biselados e iconos voxel 3D isométricos reales, junto con un Skin Studio de libertad total (RGB/HSV/Hex, pintor píxel a píxel `64×64` en vivo sobre vista 3D giratoria y biblioteca `.png` compartida con el Launcher) y `ADR-0007`.

### GUI Artesanal Tessera v2 & Iconos Voxel 3D Isométricos
- **Tipografía oficial embebida y tema artesanal (`ui_theme.rs`)**: integradas `IBMPlexSans-Regular`, `IBMPlexSans-SemiBold` e `IBMPlexMono-Regular` vía `include_bytes!` (eliminando la fuente default de `egui`), paneles de basalto biselados a 45° (`chamfered_poly`), velos atmosféricos en gradiente (`paint_horizontal_scrim`), divisores de incisión escalonada y controles pintados a medida (`cta_button`, `nav_item`, `toggle_switch`, `slider_row`, `pill_tab`, `preset_card`).
- **Iconos 3D isométricos reales (`block_icons.rs`)**: rasterizador CPU `64×64` alimentado directamente desde el atlas PBR `32×32` (`build_pbr_texture_suite`), generando proyección isométrica 2:1 de 3 caras para bloques sólidos, sub-vóxeles `4×4×4` reales para compuestos esculpidos (`CARVED_PILLAR`, `LANTERN_POST`, `STONE_SLAB`, `TIMBER_BEAM`, `MOSSY_PLINTH`) y sprites botánicos con sombra suave para Hotbar e Inventario.
- **Menú Principal, Chat, Inventario y Ajustes renovados (`ui.rs`, `inventory.rs`, `chat.rs`)**: Menú Principal cinematográfico sin botones grises pesados, Chat flotante con auto-desvanecimiento (cero recuadro gris permanente), Inventario artesanal con pestañas de categoría e inspector 3D, y Ajustes organizados por pestañas.

### Skin Studio de Libertad Total & Pintor Píxel a Píxel `64×64`
- **Diseñador Libre RGB (`config.rs`, `skin.rs`, `avatar.rs`)**: 8 canales RGB arbitrarios (`skin`, `hair`, `eye`, `shirt`, `trim`, `pants`, `boots`, `scarf`) con selector HSV 2D + Hex `#RRGGBB`, 8 plantillas, 7 peinados 3D (añadiendo `Spiky` y `None`), 6 estilos de vestimenta (`OutfitStyle`), 4 estilos de ojos (`EyeStyle`), lentes 3D (`show_glasses`), bufanda, mochila, brazos delgados (`slim_arms`) y botón `Randomize`.
- **Pintor Píxel a Píxel `64×64` en Vivo (`skin_studio.rs`, `renderer.rs`)**: lienzo interactivo con zoom por zona (`Head`, `Torso`, `Arms`, `Legs`, `Full 64×64`) y guías UV exactas, lápiz `1–3 px` con interpolación Bresenham, bote de relleno acotado a la cara UV, cuentagotas, sombreado/iluminado, borrador, simetría `Mirror X`, Undo/Redo de 64 pasos y subida directa a GPU sin E/S en disco (`TesseraRenderer::update_player_skin_rgba`) para ver cada trazo en vivo sobre la vista **3D giratoria** (`Full Body` / `Head Zoom` / `Back View`).
- **Biblioteca de Skins `.png` compartida (`config/skins/`)**: guardar, cargar, editar, duplicar, borrar e importar skins estándar `64×64` o `64×32`, compartida 1:1 entre el cliente y el **Tessera Launcher**.

### Documentación Arquitectónica (`ADR-0007`)
- **Nuevo `ADR-0007`**: añadido `docs/adr/0007-gui-editorial-y-estudio-de-skins-pixel-a-pixel.md` (enlazado en `docs/adr/README.md`) detallando IBM Plex + widgets custom sobre `egui`, el rasterizador CPU de iconos isométricos `64×64` y el desacoplamiento GPU/disco del pintor `64×64`.

---

## [v0.7.0-alpha] — 2026-11-28 *(Integrada · Skins 64×64, Objetos PBR 32×32 en Mano, Luz Diurna 3.5:1 & Pixel Art Luminoso — 89/89 tests · RX 9060 XT)*

> **Enfoque de la versión:** Sistema completo de personalización de skin `64×64` (en Launcher y con vista 3D giratoria en juego), mano ergonómica en primera persona sosteniendo bloques/compuestos/linternas/flora PBR `32×32` reales, iluminación diurna `3.5:1` luminosa con SSS en follaje, pixel art sereno con normales suaves y `ADR-0006`.

### Pixel Art `32×32` Luminoso y Sereno
- **Terreno y agua luminosos (`pixel_terrain.rs`)**: césped aterciopelado bañado por el sol (`GRASS_TOP`/`GRASS_SIDE`), tierra boscosa cálida (`DIRT`), camino ocre-arena sereno (`FOREST_PATH`) y agua aguamarina clara (`WATER`).
- **Mampostería caliza, roble miel y linterna refinada (`pixel_masonry.rs`)**: piedra caliza clara y musgosa (`STONE`/`MOSSY_STONE`) con mortero suave gris medio de `1 px` (cero zanjas negras), corteza y anillos cálidos de roble miel (`WOOD_SIDE`/`WOOD_TOP`) y `AMBER_LANTERN` en hierro forjado y vidrio crema-dorado.
- **Copas aireadas y normales suaves (`pixel_flora.rs`, `atlas.rs`)**: follaje luminoso (`avg_luma >= 105`) en esmeralda, abedul dorado de otoño, lima primaveral y pino alpino, corteza marfil de abedul, sprites botánicos nítidos y relieve normal Sobel suavizado (`0.35..0.90`) eliminando bordes duros.

### Iluminación Diurna `3.5:1` & SSS en Follaje
- **Equilibrio natural sol/cielo (`shaders/{common,voxel,water,sky,clouds,post,avatar}.slang`)**: relación `3.5:1` entre sol cálido neutro (`0.91`) y ambiente hemisférico azul cielo luminoso `(0.34, 0.50, 0.72)` más rebote cálido de tierra `(0.24, 0.21, 0.16)`, con *wrap diffuse* y translucidez a contraluz (SSS) en follaje.
- **Cielo nórdico, nubes nieve y AgX limpio**: cielo azul claro, nubes blanco nieve y tonemapping AgX sin aplastamiento gamma (`pow 1.0`, exposición `1.04`, umbral de Bloom `1.78`), preservando cuevas selladas 100 % oscuras (`skyLight == 0`).

### Personaje con Skin `64×64`, Mano Ergonómica & Objetos PBR `32×32`
- **Atlas de skin `64×64` y 5 peinados 3D (`skin.rs`, `avatar.rs`, `avatar.slang`, `renderer.rs`)**: textura `uSkinTex` (`binding(6, 0)`, filtrado `NEAREST`) con síntesis procedural y carga de PNG personalizados `64×64` (y `64×32` heredados auto-expandidos), 5 peinados 3D esculpidos (`Windswept`, `ShortCrop`, `LongCloak`, `Braided`, `Hooded`), parpadeo de ojos, bufanda animada y mochila opcional.
- **Mano ergonómica a `~36°` con 4 agarres y texturas PBR `32×32` reales**: antebrazo diagonal con manga doblada, brazalete de cuero, dedos curvados y pulgar sujetando desde abajo/detrás en 4 modos — mano vacía, bloques y compuestos `SubVoxelGrid` con texturas PBR `32×32` reales, linterna colgante de su asa superior con balanceo de péndulo y flora botánica cruzada con recorte alfa — todo unificado en `AvatarVertex` de 52 bytes.

### Personalización de Skin (Launcher + Juego) & `ADR-0006`
- **Estudio de Skin en Launcher y Live 3D Turntable en juego (`devand_core::config::PlayerSkinConfig`)**: 5 presets curados (`TesseraExplorer`, `BasaltRanger`, `BirchBotanist`, `EmberForger`, `NightNomad`), tono de piel, peinado, color de pelo, ojos, atuendo, bufanda, mochila y ruta PNG `64×64` persistidos en `config/settings.ron`; pestaña dedicada **Player Skin Studio** en el Launcher (vista previa pixel-portrait `12×16` en vivo) y **Skin Customizer** con **Live 3D Turntable** en Menú Principal y Pausa.
- **Documentación arquitectónica (`ADR-0006`)**: añadido `docs/adr/0006-sistema-de-skins-y-objetos-texturizados-en-mano.md` (enlazado en `docs/adr/README.md`) detallando el vértice unificado de 52 bytes, `PlayerSkinConfig` dual y la iluminación `3.5:1`.

---

## [v0.6.0-alpha] — 2026-11-28 *(Integrada · Pixel Art Artesanal 32×32, Iluminación Natural, GUI Editorial, Intro Devand & ADRs)*

> **Enfoque de la versión:** Salto estético integral con pixel art artesanal `32×32` en 3 módulos especializados, iluminación diurna natural y realista, intro cinematográfico de Devand exclusivamente con logo, GUI editorial Tessera v2 y documentación arquitectónica en ADRs (`docs/adr/`).

### Pixel Art Artesanal `32×32` (3 Especialistas)
- **Terreno y agua (`pixel_terrain.rs`)**: césped artesanal con flecos laterales, tierra orgánica con textura pintada, camino del bosque con guijarros/hojas caídas y superficie de agua cohesiva.
- **Mampostería, madera y linternas (`pixel_masonry.rs`)**: sillares biselados de piedra, cojines de musgo con volumen, corteza vertical y anillos concéntricos de roble, ramas y Linterna Ámbar en hierro forjado con vidrio cálido.
- **Follaje, abedul y sprites botánicos (`pixel_flora.rs`)**: racimos de hojas (`LEAF_EMERALD`, `LEAF_AUTUMN`, `LEAF_LIME`, `PINE_NEEDLES`), corteza marfil de abedul con lenticelas y sprites botánicos (`GRASS_TUFT`, `WOODLAND_FERN`, `BLUEBELL_CLUSTER`, `FOREST_MUSHROOM`) con recorte alfa nítido; las 20 capas × 3 canales PBR son integradas por `atlas.rs` con normales equilibradas.

### Iluminación Natural y Realista
- **Luz solar diurna neutra y sin quemados**: luz de día en blanco cálido neutro (`(1.00, 0.96, 0.90)` reservando el dorado intenso al atardecer real), sin tinte durazno artificial ni rostros, piedra o abedules blanqueados; piel, ojos y túnica del Explorador armonizados en `avatar.slang` / `avatar.rs`.
- **Exposición equilibrada (`0.94`) y Bloom selectivo fino**: curva AgX moderada (`pow 1.07`, saturación `1.05`) y umbral de Bloom elevado (`~1.75`, ~45 % menos intensidad) para iluminar solo fuentes HDR auténticas sin halos lechosos.
- **Materiales mate reales, GI calmado y Linternas Ámbar tipo vela**: dieléctricos secos auténticamente mate (sin brillo plástico en piedra, tierra ni madera), Ground-Bounce GI contenido y linternas en ámbar vela cálido (`(1.00, 0.72, 0.42)`) manteniendo cuevas selladas en oscuridad absoluta.

### Intro de Devand, GUI Editorial Tessera v2 & ADRs
- **Intro cinematográfico de Devand solo con logo (`intro.rs`)**: coreografía de 4 fases sobre obsidiana `#090909` con halftone radial vivo, cierre de corchetes L, destello y barrido de luz sobre `devand-isologo-blanco.png` con **cero textos**.
- **GUI Editorial Tessera v2 y Launcher unificado**: píldora Basalto legible en la hotbar, esquinas con incisiones Bronce en menús e inventario, Inspector de ítems, Chat y panel `F3` pulidos con barras de acento Pátina, y Launcher v2 bilingüe unificado con *Release news* alimentado desde `CHANGELOG.md`.
- **Architecture Decision Records (`docs/adr/`)**: creados 5 ADRs en formato MADR (`ADR-0001` a `ADR-0005` + índice `docs/adr/README.md`) documentando motor Rust/Vulkan/Slang/macOS, mundo vertical/Rayon/bloques esculpidos, iluminación natural/pixel art PBR/nubes, audio procedural/pausa determinista e identidad visual/GUI/intro.

---

## [v0.5.0-alpha] — 2026-11-28 *(Integrada · Pulido Total & Explorador Tessera v2 — 0 bloques nuevos)*

> **Enfoque de la versión:** **0 bloques ni ítems nuevos** — pulido integral de arte, personaje, atmósfera, claro inicial, sensación de control y ambiente sonoro.

### Explorador Tessera v2 & Gráficos
- **Explorador Tessera v2 articulado en 2 segmentos**: codos y rodillas reales con tobillos plantados al suelo, parpadeo natural de ojos, bufanda de 4 segmentos animada por velocidad/vuelo, mochila de lona con manta Hueso y brújula de bronce, animaciones completas (reposo, caminata, sprint, agachado, salto/aterrizaje elástico, nado y vuelo) y manga/mano enguantada en primera persona.
- **Sombras reales del personaje y shader PBR**: el explorador en 3ra persona e isométrica proyecta sombras solares en tiempo real (`vsAvatarShadow`) y recibe sombras CSM del mundo con respuesta PBR diferenciada para metal, cuero y tela.
- **Atmósfera, agua, nubes y texturas PBR `32×32`**: follaje y césped más armónicos y pictóricos, sillares/corteza/linternas con biseles normales más profundos, borde luminoso plateado (*silver-lining*) en nubes, espuma animada en orillas del agua, destellos GGX estables y curva editorial AgX Punchy refinada.

### Claro Inicial, Bosques & Luz
- **Bosques esculpidos sin hojas flotantes**: raíces ensanchadas en robles, abedules, pinos y troncos secos, y poda automática garantizando cero voxeles de follaje huérfanos.
- **Claro inicial y puente de ruina anclado a tierra**: eliminadas las plataformas flotantes y sustituidas por un puente/arco de ruina grounded, estanque de 3 bloques de profundidad con pilotes de madera y linternas sumergidas, y degradado suave de luz solar bajo techos y arcos (manteniendo cuevas cerradas a `sky_light == 0.0`).

### Sensación de Control, Cámara & UI
- **Movimiento y cámara**: *coyote time* + *jump buffer* (`0.10 s`), transición suave de altura ocular al agacharse (`1.62 m ↔ 1.30 m`), amortiguación asimétrica de cámara en 3ra persona y compresión elástica al aterrizar.
- **Micro-pulido de HUD, Menú y CI**: punto central Pátina en la retícula al apuntar, acento Pátina + transición `equip_dip` en hotbar, órbita escénica despejada en el Menú Principal y actualización de `.github/workflows/ci.yml` a `actions/checkout@v5`.

### Ambiente Sonoro Vivo
- **Paisaje sonoro dinámico y Foley ampliado**: brisa sutil del bosque, viento de altura (`>85 m`), quietud subterránea en cuevas y transición sumergida (100 % congelable en pausa), junto con **4 variantes Foley no repetitivas** por evento y cadencia estéreo L/R en pasos.

### Tessera Launcher
- **Portada y Novedades**: acceso a la versión más reciente desde Inicio y búsqueda en las notas incluidas con el launcher.
- **Instalaciones y consola**: selector de versión en Inicio, registro de compilaciones locales y seguimiento opcional del registro de juego. Los mundos se eligen en el menú de la versión iniciada.

---

## [v0.4.1-alpha] — 2026-11-28 (`ac4e86d`) *(macOS Apple Silicon M1 & CI)*

### Motor & Gráficos (MoltenVK / Apple Silicon)
- **Portabilidad Vulkan / MoltenVK (`devand_rhi` & `devand_render`)**: carga automática de `libvulkan.1.dylib` en macOS (`$VULKAN_SDK`, `~/VulkanSDK/*/macOS`, `/usr/local`, `/opt/homebrew`), soporte para `VK_KHR_portability_enumeration` y `VK_KHR_portability_subset`, consulta dinámica de features Vulkan 1.2/1.3, seguridad en *timestamp queries* y MSAA adaptativo, y detección multiplataforma de `slangc`.

### Físicas, Entrada & Pantalla Retina
- **Ergonomía nativa en macOS**: captura de cursor priorizando `CursorGrabMode::Locked`, acumulador suave de `PixelDelta` (~`24 px`/slot) para *trackpad* y Magic Mouse, escalado Retina `2×` HiDPI 1:1 y etiquetas legibles para `Cmd` y `Option`.

### Launcher, Scripts Nativos & CI
- **Launcher multiplataforma (`tessera_launcher`)**: inyección automática de `VULKAN_SDK`, `DYLD_LIBRARY_PATH` y `VK_ICD_FILENAMES` (`MoltenVK_icd.json`) al ejecutar `tessera_client` en macOS, además de apertura nativa de `docs/changelog.html` (`open` / `xdg-open` / `cmd /C start`).
- **Scripts de macOS Apple Silicon**: añadidos `scripts/setup_macos.sh` (verificación de entorno, compilación de los 11 shaders Slang, tests y compilación) y `Launch_Tessera.command` (doble clic directo desde Finder), junto con la guía rápida en `README.md`.
- **GitHub Actions CI (`.github/workflows/ci.yml`)**: verificación y pruebas automatizadas del workspace en matriz `windows-latest` + `macos-14` (Apple Silicon ARM64).

---

## [v0.4.0-alpha] — 2026-11-27 (`1457f40`) *(Iluminación Real, Bloques Esculpidos & Presets)*

### Motor & Gráficos
- **Corrección de fugas de luz subterráneas y oscuridad real en cuevas**: los chunks subterráneos sin cargar por debajo de la superficie se tratan como roca opaca en `LocalSkyField`, haciendo que cuevas cerradas como `Y = -287` queden totalmente oscuras (`sky_light = 0.0`); el objeto en mano también se atenúa bajo tierra junto con mejoras generales de iluminación y selección *wireframe*.
- **Partículas de ruptura texturizadas PBR `32×32` e iluminadas**: las partículas al romper bloques muestrean ahora la textura real del bloque desde el atlas `32×32` y reciben iluminación en tiempo real (invisibles en oscuridad sin luz).
- **Modelos 3D en mano a proporción real `1:1` y base ortonormal**: anclados directamente a los ejes ortonormales de cámara (`right`, `up`, `view_forward`) con *swing* acotado para evitar derivas al correr, volar rápido o hacer clic repetido.
- **Presets completos de calidad gráfica**: soporte integral para `Low`, `Medium`, `High`, `Ultra` y `Custom`, con controles independientes de *Shader Quality* (`Fast` / `Standard` / `Cinematic`), *Shadow Quality* (`Off`..`Ultra`), *Cloud Quality* (`Off`..`High`), *HDR Bloom* y *Render Distance* ampliado hasta `20` chunks en juego y Launcher.

### Mundo & Voxels
- **Bloques arquitectónicos esculpidos que se rompen en conjunto**: reemplazados los diminutos `Micro Carved Stones` por cinco bloques compuestos de gran escala (`Carved Stone Pillar`, `Stone Lantern Post`, `Timber Crossbeam`, `Carved Stone Slab` y `Mossy Ruin Plinth`).
- **Límite vertical inclusivo exacto `Y = -512..=512`**: extendido el techo constructivo y de chunks hasta `Y = 512` inclusive (antes `511`), manteniendo el lecho irrompible en `Y = -512`.

### Físicas & Gameplay
- **Turbo de velocidad al correr volando (`~2.6×` + FOV dinámico)**: volar con `Sprint` acelera de `13.5 m/s` a `35.0 m/s` (y velocidad vertical hasta `25.2 m/s`) con aumento suave de FOV (`+6.5°`).
- **Colocación automática continua con clic derecho mantenido**: dejar presionado el botón derecho coloca bloques de forma continua y fluida.

### Audio & UI
- **Audio Foley orgánico y seco (sin tonos tipo «slot»)**: rediseñados `HotbarTick`, `UiClick`, `InventoryOpen`/`Close` (roce de tela/pergamino) y `CrystalAmber` (golpe seco de hierro y vidrio amortiguado), eliminando campanas y pitidos metálicos y equilibrando volúmenes de pasos y saltos.
- **Launcher Settings renovado**: presets `Low`–`Ultra` (`Custom` automático), Shaders, Sombras, Nubes, Bloom, distancia `4..=20` chunks y controles de Volumen Maestro, SFX y Silenciar directamente en el Tessera Launcher.

---

## [v0.3.0-alpha] — 2026-11-27 *(Integrada · Audio Espacial, Rendimiento & PBR 32×32)*

### Audio Procedural Espacial (`devand_audio`)
- **Motor de audio estéreo 3D en tiempo real**: implementado `devand_audio` sobre `cpal` con mezclador de **32 voces**, limitador suave `tanh`, paneo 3D *equal-power*, atenuación por distancia y respaldo silencioso automático en entornos sin dispositivo de audio.
- **Síntesis Foley por material**: 3 variantes procedurales por evento cubriendo los 18 ítems del inventario (pasto, tierra, piedra, madera, follaje, cristal ámbar y agua) al romper o colocar bloques y micro-voxels, pasos sincronizados a la superficie bajo los pies, salto, aterrizaje, chapoteo y brazada de natación.
- **Filtro paso-bajo submarino (`460 Hz`) y pausa total**: filtro Butterworth de 2 polos en vivo (`18 kHz` ↔ `460 Hz`, >95 % de atenuación >2.2 kHz) con ambiente sumergido; pausar con `ESC` congela y silencia el audio del mundo manteniendo audibles los clics de interfaz.
- **Controles de audio y chat**: añadidos *Volumen Maestro*, *Volumen SFX* y *Silenciar Audio* en Ajustes (persistidos en `settings.ron`), comandos `/volume <0..100>` y `/mute`, y retroalimentación sonora en menú, hotbar e inventario (`E`).

### Rendimiento CPU + GPU sin tirones
- **Generación y meshing de chunks en paralelo con `rayon` (5.63× más rápido)**: 36 chunks `32³` detallados se mallan en `11.30 ms` frente a `63.66 ms` en serie (paridad exacta vértice a vértice) y 52 chunks en streaming en `17.36 ms` (~`0.33 ms/chunk`).
- **Caché `3×3×3` de vecindario y presupuesto por frame**: `ChunkNeighborhood` elimina ~67,000 búsquedas en `HashMap` por chunk y `take_dirty_meshes(Some(14))` mantiene el vuelo rápido libre de tirones.
- **Cero bloqueos `vkDeviceWaitIdle()` en ejecución**: reemplazados por una cola diferida de destrucción de buffers Vulkan indexada por número de serie de frame.
- **Shadow cascade ortho frustum culling ajustado**: descarte por frustum ortográfico en espacio de luz en las cascadas CSM cercana (`24 m`) y lejana (`148 m`) con margen de viento de `0.25 m`.

### Calidad Visual PBR `32×32` & Iluminación
- **Atlas PBR artesanal `32×32`**: duplicada la resolución de las 20 capas × 3 canales PBR (Albedo sRGB, normales micro-biseladas desde altura por filtro Sobel y Roughness/Metallic/AO/Emissive con 6 niveles mip).
- **Ground-Bounce GI, brillo húmedo y neblina aérea solar**: rebote solar cálido bajo voladizos y copas manteniendo cuevas oscuras, oscurecimiento y brillo húmedo (`roughness -> 0.14`) en orillas/lechos sumergidos, y neblina `evalAerialHazeHDR` hacia el horizonte.
- **Astillas 3D táctiles al romper bloques**: ráfagas breves de 10–14 fragmentos 3D con gravedad (`0.35–0.55 s`) congelables al 100 % en pausa (los orbes ambientales siguen desactivados).

---

## [v0.2.0-alpha] — 2026-11-27 *(Integrada · Motor & Gameplay Overhaul)*

### Motor & Gráficos
- **Nubes volumétricas sin patrón de rejilla y adaptadas por altura**: implementado *2D Greedy Merging* por nivel de altura con `depth_write` y *backface culling* para erradicar las líneas de sobredibujo; capas reorganizadas por altitud (`Y 112..126`, `Y 212..246`, `Y 360..378`) sincronizadas 1:1 con sombras reales y niebla interior.
- **Agua mejorada y visión submarina auténtica**: normales animadas en 3 octavas, reflejos Fresnel del cielo, destellos especulares HDR, espuma en orillas, cáusticas solares animadas en bloques sumergidos y niebla exponencial turquesa con refracción sutil al sumergir la cámara.
- **Sombras CSM más nítidas**: radio cercano más ajustado alrededor del foco visual, sesgo por normal y pendiente sin *shadow acne* ni *peter-panning* (en bloques `1 m` y micro-voxels `0.125 m` / `0.25 m`), penumbra Poisson de 16 muestras y sombreado de contacto en grietas.
- **Modelos 3D reales en mano**: sustituidos los bloques planos por modelos 3D multiparte en primera y tercera persona (linterna de ámbar con armazón y núcleo HDR, bloques esculpidos con relieve, bloque de agua cristalino, flora en miniatura y cúmulos de micro-voxels).
- **Orbes flotantes temporales desactivados**: deshabilitado el pase de partículas flotantes de prueba para mantener el paisaje despejado.

### Físicas & Gameplay
- **Pausa real total (`ESC`) y eliminación del temblor en el aire**: la pausa congela el reloj del mundo (`world_elapsed`) deteniendo nubes, agua, viento del follaje, partículas y ciclo día/noche, y captura un `paused_alpha` congelado para evitar cualquier vibración al pausar en pleno salto.
- **Caminata suave sin saltitos**: eliminado el rebote vertical brusco del balanceo de cámara y endurecido el sondeo de suelo Swept-AABB sobre costuras de bloques y chunks.
- **Regreso del modo vuelo con `F`**: restaurado el atajo `F` (`KeyAction::Fly`) con ascenso (`Space`), descenso (`Shift`/`Sneak`) y aceleración (`Sprint`), sin interferir con el salto continuo manteniendo `Space`.
- **Físicas reales de natación**: amortiguación al entrar al agua, arrastre hidrodinámico, flotabilidad natural, natación libre en 3D según la mirada, ascenso con `Space`, buceo con `Sneak` y salto limpio hacia bloques de orilla.

### Mundo & Voxels
- **Destrucción instantánea sin lag de ramas, hojas y flora**: particionado espacial por árbol y columna con mallas en caché para evitar remallados globales; hierba, helechos, campanillas y hongos rojos ahora también se pueden apuntar y romper al instante.
- **Micro-voxels de `0.125 m` (`1/8 m`) sin romper la lógica de `1 m`**: capa dispersa `8×8×8` por bloque con raycast jerárquico preciso, colocación y rotura por micro-célula, mallado con culling entre vecinos sin Z-fighting, colisión segura y estructura de muestra junto a la plaza inicial.
- **Catálogo unificado de bloques e ítems**: incorporados ítems de flora y cinco materiales micro-voxel dedicados (`Micro Piedra`, `Micro Roble`, `Micro Ladrillo`, `Micro Ámbar`, `Micro Musgo`).

### UI & Identidad
- **Menú principal 100% independiente**: `MainMenu` y `DevandIntro` bloquean y ocultan completamente `F3`, HUD, hotbar, inventario y chat, incluso iniciando con `--debug-hud`.
- **Inventario completo (`E`) y hotbar de 9 slots**: nueva ventana modal con estética Tessera v2, categorías, búsqueda en vivo y asignación rápida a los 9 slots (`1`–`9` y rueda del ratón).
- **Badge superior derecho `Tessera - versión`**: indicador discreto en partida activa que se oculta automáticamente al abrir el panel derecho de `F3`.
- **Changelog interactivo y preservación de versión anterior**: creada la página web `docs/changelog.html`, la pestaña `Changelog` en el Launcher y conservada la compilación jugable anterior intacta en el Escritorio (`Desktop\Tessera`).

---

## [v0.1.2-alpha] — 2026-11-27 (`763d419`)

### Mundo & Voxels
- **Mundo vertical `Y = -512..+512`**: ampliado el rango vertical jugable a 1024 bloques de altura.

### Motor & Gráficos
- **3 capas de nubes isométricas**: sombras proyectadas diferenciadas en el terreno y niebla interior volumétrica al atravesar cada capa.

### UI & Identidad
- **Chat y consola de comandos (`T` / `/`)**: historial de mensajes y comandos rápidos en partida.
- **Identidad gráfica oficial Devand v2 (`devand.net`) + Tessera v2**: aplicada en la intro cinemática, cliente, launcher e íconos del sistema operativo.

---

## [v0.1.1-alpha] — 2026-11-27 (`457c5c0`)

### Físicas & Gameplay
- **Salto continuo responsivo**: corregida la cadencia al mantener presionada la barra espaciadora (`Space`).

### Mundo & Voxels
- **Árboles esculpidos en micro-voxels `0.25 m`**: generación sin Z-fighting y totalmente talables y rompibles.

---

## [v0.1.0-alpha] — 2026-11-27 (`198dbdf`)

### Motor & Gráficos
- **Fundación de Devand Engine**: motor en Rust sobre Vulkan 1.4 HDR 16F + 4× MSAA con shaders Slang compilados a SPIR-V.
- **Iluminación y postproceso**: sombras CSM con filtrado Poisson, tonemapping AgX y Bloom Dual-Kawase.

### Mundo & Voxels
- **Binary Greedy Meshing `32³`**: mallado voxel eficiente con persistencia comprimida en Zstd.

### Físicas & Gameplay
- **Simulación a 60 Hz y cámara 3ra persona**: colisiones Swept-AABB y vista intercambiable en primera persona y tercera persona frontal/trasera.

### UI & Identidad
- **Telemetría `F3` y Launcher `iced`**: panel diagnóstico completo y lanzador nativo de escritorio.
