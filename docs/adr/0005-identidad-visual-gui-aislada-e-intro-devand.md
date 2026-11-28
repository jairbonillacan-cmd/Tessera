# ADR-0005: Identidad Visual Tessera v2 / Devand v2, GUI Aislada, Intro sin Texto y Explorador Articulado

- **Estado**: Aceptado
- **Fecha**: 2026-11-28
- **Crates / Módulos afectados**: `crates/tessera_client/src/{intro,ui,inventory,chat,main,brand}.rs`, `crates/tessera_launcher/src/main.rs`, `crates/devand_render/src/avatar.rs`, `shaders/{avatar,shadow}.slang`, `docs/changelog.html`, `CHANGELOG.md`

## Contexto

La primera versión funcional de Tessera (`v0.1.0-alpha`) usaba superposiciones de prototipo que filtraban elementos de juego dentro del menú principal (por ejemplo `F3`, hotbar o chat activos con `--debug-hud`), un personaje de bloque rígido sin sombras propias, objetos en mano desproporcionados que derivaban al moverse rápido, y una pantalla de entrada con textos superpuestos que restaban impacto a la marca del estudio.

A partir de `v0.1.2-alpha` hasta `v0.6.0-alpha`, el proyecto consolidó la identidad oficial **Devand v2** (`devand.net`) y **Tessera v2** (*Supervivencia Voxel*), exigiendo coherencia total entre intro, cliente `egui`, personaje 3D, lanzador de escritorio `iced` y documentación pública de cambios.

## Decisión

1. **Sistema de diseño oficial Tessera v2 & Devand v2 unificado**:
   - Todos los entornos visuales (cliente `egui`, launcher `iced` y web `docs/changelog.html`) comparten exactamente la misma paleta y activos (`assets/brand/supervivencia-v2/` y `assets/brand/devand/`):
     - Superficies: **Basalto** (`#121819`), **Deep Basalto** (`#0D1213`), **Dock** (`#1A2223`), **Pizarra** (`#273232`) y bordes `#334141`.
     - Tipografía y acentos: **Hueso** (`#F1E9D6`), **Pátina** (`#A5D9C2`), **Bronce** (`#BA9C77`), **Brasa** (`#EF966F`) y firma monocroma **Devand** (`#090909`, `devand.net`).
2. **Menú Principal 100 % independiente y micro-pulido de HUD (`crates/tessera_client/src/{main,ui,inventory,chat}.rs`)**:
   - `ScreenState::MainMenu` y `ScreenState::DevandIntro` bloquean estrictamente la renderización y los atajos de `F3`, HUD de juego, hotbar de 9 slots, inventario (`E`), chat (`T`/`/`) e insignia de versión, incluso al iniciar con `--debug-hud` o regresar desde una partida.
   - En partida activa (`ScreenState::Playing`), se muestra una insignia discreta `Tessera - <versión>` arriba a la derecha que se oculta automáticamente al abrir el panel derecho de `F3` para evitar solapamientos.
   - La retícula añade un punto central Pátina al apuntar a un bloque o planta; la barra rápida de 9 slots y el modal de Inventario (`E`) incorporan pestañas por categoría, búsqueda en vivo y asignación por clic o teclas `1`–`9`.
   - En macOS Retina (`2×`), `WindowEvent::ScaleFactorChanged` sincroniza `pixels_per_point` y el swapchain en píxeles físicos para mantener la interfaz y la mira centrada 1:1.
3. **Intro cinematográfico de Devand exclusivamente con logo, sin textos (`crates/tessera_client/src/intro.rs`)**:
   - La secuencia de apertura presenta únicamente el logo oficial de **Devand** sobre fondo monocromo oscuro con animación limpia y sobria, eliminando subtítulos, lemas o etiquetas técnicas que ensucien la entrada del estudio.
4. **Explorador Tessera v2 articulado en 2 segmentos y modelos en mano 1:1 (`crates/devand_render/src/avatar.rs`, `shaders/{avatar,shadow}.slang`)**:
   - El avatar pasa a una silueta de supervivencia esculpida (~4,500 vértices, manteniendo intacto el layout de 40 bytes de `AvatarVertex`) con túnica Basalto/Pizarra, adornos Pátina, arnés/botas Bronce, mochila con manta Hueso y brújula, parpadeo natural de ojos, bufanda de 4 segmentos animada y extremidades articuladas con codos, rodillas y tobillos plantados al suelo.
   - En 3ra persona e isométrica proyecta sombras reales en las cascadas CSM (`vsAvatarShadow`) y recibe sombras del mundo con respuesta PBR diferenciada (tela mate, cuero, metal).
   - En 1ra persona, los objetos sostenidos se renderizan como modelos 3D multiparte a proporción real `1:1` acompañados por manga/mano enguantada, anclados a la base ortonormal de cámara (`right`, `up`, `view_forward`) con *swing* acotado y transición `equip_dip` para evitar cualquier deriva al correr o volar a `35 m/s`.
5. **Launcher nativo en `iced 0.14` y Changelog interactivo sin dependencias externas (`crates/tessera_launcher/src/main.rs`, `docs/changelog.html`, `CHANGELOG.md`)**:
   - Se mantiene un lanzador GPU ligero separado del cliente con pestañas `Play`, `Worlds`, `Changelog`, `Settings` (incluyendo presets `Low`/`Medium`/`High`/`Ultra`/`Custom`, calidad de shaders/sombras/nubes, Bloom, distancia `4..=20` chunks y volumen) y `Console`.
   - El historial oficial se publica simultáneamente dentro del Launcher, en `CHANGELOG.md` y en una página web editorial autónoma (`docs/changelog.html`, cero CDNs, filtros por categoría y búsqueda en vivo) accesible en un clic con el botón *"Open Full Web Changelog ↗"* (`start` / `open` / `xdg-open`).

## Alternativas consideradas

1. **Launcher web empaquetado con Electron / Tauri**:
   - *Ventajas*: ecosistema HTML/CSS completo para el lanzador.
   - *Motivo de descarte*: añade un runtime Chromium/WebView pesado y separa la pila tecnológica del workspace Rust; `iced 0.14` reutiliza directamente `devand_core` (`GameSettings`, `WorldMeta`, `AppPaths`, `LaunchOptions`) con tipado compartido en tiempo de compilación.
2. **Integrar el menú principal dentro del mismo overlay del HUD de partida**:
   - *Ventajas*: un solo bucle de dibujo UI.
   - *Motivo de descarte*: ya había provocado fugas de `F3`, chat y hotbar sobre la pantalla de título; separar explícitamente por `ScreenState` elimina esa clase de errores de raíz.
3. **Alojar el changelog solo en Markdown o depender de frameworks CDN en HTML**:
   - *Ventajas*: menor mantenimiento inicial.
   - *Motivo de descarte*: abrir `docs/changelog.html` localmente sin internet desde el Launcher exige cero dependencias externas y una experiencia acorde a la identidad editorial Tessera v2.

## Consecuencias

- **Positivas**:
  - Cohesión de marca de extremo a extremo desde el primer fotograma de la intro de Devand hasta el Launcher, el Explorador 3D y la web de Changelog.
  - Cero regresiones de solapamiento entre Menú Principal y HUD de juego, verificado mediante capturas automatizadas (`--capture`).
  - Configuración sincronizada sin duplicar esquemas entre `tessera_launcher` y `tessera_client` vía `devand_core::config::GameSettings` (`config/settings.ron`).
- **Compromisos / Riesgos**:
  - Mantener sincronizados los hitos entre `CHANGELOG.md`, `docs/changelog.html` y `CHANGELOG_RELEASES` en `tessera_launcher` requiere disciplina en cada corte de versión (o una futura generación automática a partir de un único archivo fuente de notas de versión).
