# ADR-0004: Audio Procedural Espacial (`devand_audio`) y Pausa Determinista sin Temblor

- **Estado**: Aceptado
- **Fecha**: 2026-11-28
- **Crates / Módulos afectados**: `crates/devand_audio`, `crates/devand_physics/src/controller.rs`, `crates/devand_core/src/{config,time}.rs`, `crates/tessera_sim/src/sim.rs`, `crates/tessera_client/src/main.rs`

## Contexto

Un juego de supervivencia voxel exige retroalimentación táctil inmediata en cada interacción (pisar hierba o piedra, romper madera, zambullirse en agua, sentir el viento en las cumbres o el silencio en una cueva) y un sistema de pausa absolutamente impecable.

Dos problemas clave emergieron en las pruebas de juego:
1. **Pausa incompleta y temblor en el aire (`v0.1.x`)**: pausar con `ESC` detenía la simulación física pero seguía avanzando el reloj real de los shaders (nubes, agua, viento y partículas continuaban moviéndose) y, si el jugador pausaba en pleno salto (`prev_pos != pos`), la interpolación de cámara oscilaba provocando un temblor constante de pantalla.
2. **Audio ausente y posterior feedback «demasiado tipo slot» (`v0.3.0-alpha` → `v0.4.0-alpha`)**: tras construir el primer motor de audio procedural, algunos tonos de interfaz (`HotbarTick`, `UiClick`, `InventoryOpen`) y `CrystalAmber` contenían armónicos brillantes o campanas largas percibidas como efectos de máquina tragamonedas (*slot-machine*).

## Decisión

1. **Crate dedicado `crates/devand_audio` en Rust puro sobre `cpal`**:
   - Mezclador estéreo en tiempo real de **32 voces** (`MAX_VOICES = 32`) con limitador suave `C1 tanh`, anillo de comandos sin bloqueos entre hilo principal e hilo de audio, y modo *headless* silencioso automático (`AudioEngine::new_headless`) cuando no existe dispositivo de salida o durante capturas/CI.
   - Espacialización 3D *equal-power* + atenuación por distancia respecto al oyente (`update_listener(pos, forward, right)`), alimentada desde el bus de eventos `SimSoundEvent` de `tessera_sim`.
2. **Síntesis Foley orgánica seca (sin tonos tipo «slot») y 4 variantes sin repetición**:
   - Cada evento de material (`Grass`, `Dirt`, `Stone`, `Wood`, `Foliage`, `CrystalAmber`, `Water` — mapeando automáticamente los 18 ítems incluyendo bloques esculpidos) se sintetiza al iniciar en un banco cacheado con **4 variantes distintas** (`VARIANTS_PER_SOUND = 4`) y barajado no repetitivo.
   - Se eliminan campanas, arpegios y pitidos agudos: `HotbarTick` es un golpe seco de madera/cuero de `~22 ms` filtrado a `1.55 kHz` (`gain = 0.18`), `UiClick` un toque sordo de `~26 ms` (`1.85 kHz`), `InventoryOpen`/`Close` un roce filtrado de tela/pergamino, y `CrystalAmber` un impacto amortiguado de hierro y vidrio sin resonancias largas.
   - Jerarquía de volúmenes equilibrada (pasos con cadencia estéreo alterna L/R por debajo de roturas y colocaciones) + controles de *Volumen Maestro*, *Volumen SFX* y *Silenciar* en Ajustes (`settings.ron`), Launcher y chat (`/volume`, `/mute`).
3. **Filtro submarino en vivo y paisaje sonoro ambiental (`LivingAmbience`)**:
   - Al sumergir la cámara (`set_underwater(true)`), un filtro paso-bajo **Butterworth de 2 polos** transiciona suavemente de `18 kHz` a **`460 Hz`** (>95 % de atenuación por encima de `2.2 kHz`) mezclado con un ambiente hidroacústico cálido.
   - `set_environment(sky_light, altitude)` adapta sin clics (`tau = 0.28 s`) una capa ambiental cero-asignaciones: brisa suave del bosque al aire libre (`-37 dBFS`), viento de altura por encima de `85 m` (`HIGH_ALTITUDE_START_M`) y quietud subterránea en cuevas cerradas (`sky_light < 0.1`).
4. **Arquitectura de pausa determinista total (`world_elapsed` + `paused_alpha`)**:
   - `TesseraApp` mantiene un reloj de mundo explícito `world_elapsed: f32` que **solo avanza en `ScreenState::Playing`**; todas las animaciones CPU/GPU (nubes, agua, viento del follaje, cáusticas, partículas de ruptura, parpadeo del personaje, `equip_dip` y ciclo día/noche) leen exclusivamente `world_elapsed`.
   - `FixedTimestep` (`crates/devand_core/src/time.rs`) expone `alpha(&self) -> f32` puro y sin efectos secundarios. Al entrar en `ScreenState::Paused`, se captura `paused_alpha = timestep.alpha()`, se limpian teclas/deltas de ratón y se congela `PlayerController::build_camera` con `paused_alpha` fijo (verificado bit a bit en test unitario incluso en pleno salto).
   - `audio.set_paused(true)` congela y silencia inmediatamente las voces de mundo y el ambiente vivo mientras mantiene audibles los clics de navegación del menú de pausa; al reanudar se reinicia `last_frame = Instant::now()` para evitar saltos de `dt`.

## Alternativas consideradas

1. **Librerías externas de audio pesadas (FMOD / Wwise) o banco de archivos `.wav`/`.ogg`**:
   - *Ventajas*: librerías Foley grabadas en estudio con gran realismo.
   - *Motivo de descarte*: licencias propietarias o decenas de megabytes de assets binarios en Git; la síntesis procedural en Rust puro ocupa cero bytes en disco, compila idénticamente en Windows y macOS ARM64 y permite ajustar el carácter acústico al instante por código.
2. **Pausar únicamente `timestep.advance()` dejando el tiempo real en shaders**:
   - *Ventajas*: menos estado que propagar al renderizador.
   - *Motivo de descarte*: genera una pausa «falsa» donde agua, nubes, partículas y audio siguen vivos y donde la cámara vibra si el acumulador de interpolación varía.

## Consecuencias

- **Positivas**:
  - Pausa real verificable al 100 %: congelación simultánea de físicas, cámara (cero temblor en el aire), shaders, partículas y audio de mundo.
  - Audio inmersivo, ligero, determinista y sin dependencias nativas externas más allá del backend OS de `cpal` (`12/12` tests verdes incluyendo prueba espectral de atenuación submarina y no-slot).
  - La arquitectura de `world_elapsed` habilita naturalmente futuros efectos de cámara lenta o depuración frame a frame.
- **Compromisos / Riesgos**:
  - El realismo de materiales complejos (p. ej. música ambiental o criaturas futuras) podría requerir combinar en fases posteriores la síntesis Foley actual con pistas o muestras decodificadas (`symphonia`/`lewton`) sobre el mismo mezclador de 32 voces.
