# Changelog — Tessera

Historial oficial de cambios de **Tessera** y **Devand Engine** (`devand.net`).  
Para explorar esta bitácora de forma visual con filtros por categoría y búsqueda en vivo, abre [`docs/changelog.html`](docs/changelog.html) en tu navegador o accede desde la pestaña **Changelog** del Tessera Launcher.

---

## [v0.4.1-alpha] — 2026-11-28 *(En integración actual · macOS Apple Silicon M1 & CI)*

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
