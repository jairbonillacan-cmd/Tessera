# ADR-0011: Hidrodinámica Celular Conservativa, Presión Hidrostática, Superficie Libre de 4 Esquinas y Flotabilidad

- **Estado**: Aceptado *(evoluciona el flujo celular acotado de ADR-0008 y el mallado/shader de agua de ADR-0010)*
- **Fecha**: 2026-11-28
- **Crates / Módulos afectados**: `crates/devand_voxel/src/{fluid,chunk,storage,world,mesher}.rs`, `crates/tessera_sim/src/sim.rs`, `crates/devand_physics/src/controller.rs`, `crates/devand_render/src/chips.rs`, `shaders/water.slang`, `crates/tessera_client/src/{main,ui}.rs`, `crates/devand_core/src/lib.rs`

## Contexto

Aunque `v0.9.0-alpha` y `v0.9.2-alpha` introdujeron expansión celular acotada (`<= 3` bloques), corrientes básicas y caras volumétricas de agua con mejor visibilidad (`alpha 0.48..=0.92`), el comportamiento del fluido seguía siendo binario (`BlockId::WATER` lleno o vacío):

1. **Sin conservación real de masa ni presión hidrostática**:
   - Un cubo de agua colocado sobre terreno plano no conservaba un volumen medible ni podía nivelarse en charcos someros, vaciar pendientes por completo o subir por el brazo opuesto de un tubo en U (*vasos comunicantes*); además, colocar bloques sólidos dentro de un estanque simplemente destruía el agua en lugar de desplazarla.
2. **Geometría escalonada y agua sin dirección visible de corriente**:
   - Sin alturas por esquina ni vector de velocidad por vértice, las cascadas y corrientes carecían de pendientes suaves, labios curvos, advección de ondas a lo largo del flujo y espuma dinámica en rápidos.
3. **Interacción física binaria para jugador y fragmentos**:
   - Pisar un charco de pocos centímetros activaba el mismo comportamiento que nadar en un estanque profundo, y los micro-vóxeles `4×4×4` de madera, hojas o piedra caían igual dentro del agua sin respetar su densidad física (`BlockDef::density`).

## Decisión

1. **Motor celular conservativo con presión hidrostática y persistencia retrocompatible (`devand_voxel::fluid`, `chunk.rs`, `storage.rs`, `world.rs`, `tessera_sim`)**:
   - Cada `Chunk` almacena un campo opcional y compacto `fluid: Option<Box<[u8; CHUNK_VOLUME]>>`, garantizando **cero bytes extra** de memoria en chunks completamente secos.
   - La persistencia en disco (`storage.rs`) guarda el campo fluido dentro del mismo archivo Zstd mediante un trailer retrocompatible **`b"FLUD"`**, permitiendo cargar mundos anteriores sin migraciones destructivas.
   - **Cuantización de masa `0..=80`**: `FLUID_MAX_LEVEL = 64` representa una celda llena en superficie libre, más hasta **`+16` unidades de compresión hidrostática** bajo columna de agua para resolver presión y vasos comunicantes / tubos en U.
   - **Solver por lotes a `20 Hz` en `tessera_sim`**:
     - Caída gravitatoria (`-Y`), nivelación lateral con tensión superficial (`>= 4/64` en suelo plano seco para evitar películas infinitas, y drenaje completo hasta `0` en pendientes), y descompresión ascendente (`+Y`) para vasos comunicantes.
     - **Conservación exacta de masa global** verificable mediante `total_fluid_mass()`.
     - **Desplazamiento de Arquímedes** al colocar bloques sólidos dentro del agua (empuja el fluido desplazado hacia celdas vecinas libres en lugar de borrarlo).
     - Convergencia a reposo estricto con **`0` celdas activas** cuando el estanque se estabiliza, manteniendo coste CPU cero en agua quieta.
2. **Mallado de superficie libre en 4 esquinas, normales continuas C⁰ por vértice y shader advectado sin cambiar el layout Vulkan (`mesher.rs`, `shaders/water.slang`)**:
   - `mesher.rs` interpola alturas suaves en las **4 esquinas `2×2`** de cada celda fluida (`0.08 m..0.88 m`, uniéndose a `1.0 m` bajo celdas sumergidas y formando labios curvos en cascadas) y genera **paredes laterales trapezoidales sin costuras** adaptadas a las alturas contiguas.
   - Para eliminar pliegues diagonales por triángulo en rampas y cascadas, `mesher.rs` calcula **normales suaves continuas C⁰ por vértice** mediante diferencias centrales `(dh_dx, dh_dz)` sobre las 4 columnas vecinas, en lugar de reconstruir derivadas planas por triángulo en el fragment shader.
   - Todos los datos hidrodinámicos se empaquetan directamente en `VoxelVertex` **sin modificar el layout de vértices Vulkan**:
     - `uv` transporta el vector de flujo horizontal `flow_vel.xz`;
     - bits `3..11` en caras `+Y` empaquetan la normal suave C⁰ `(dh_dx, dh_dz)` con centro exacto `0.0` en `7` (fijando `tiles::WATER = 19.0` como capa constante en `water.slang`);
     - bits `13..21` empaquetan `flow_speed`;
     - bits `28..32` empaquetan `depth_norm` (`1..=15`).
   - `shaders/water.slang` decodifica las normales suaves continuas C⁰ por vértice, advecta ondas y textura `WATER` a lo largo del vector de flujo, genera **espuma de encaje traslúcida** (`totalFoam * 0.68`) en rápidos y cascadas según `flowSpeed`, y gradúa la opacidad según profundidad (`alpha 0.34..0.52` en charcos someros → `0.48..0.92` en estanques profundos).
3. **Hidrodinámica de jugador, flotabilidad por densidad de micro-vóxeles y diagnóstico (`controller.rs`, `chips.rs`, `main.rs`, `ui.rs`)**:
   - `PlayerController` distingue con precisión dos regímenes:
     - **Vadeo en charcos someros** (`0.04 <= water_submersion < 0.34`): el jugador permanece en tierra (*grounded*) pudiendo caminar y saltar con arrastre leve del agua.
     - **Nado profundo** (`water_submersion >= 0.34 || eyes_underwater`): flotabilidad de Arquímedes + arrastre y empuje por la corriente 3D de cascadas y ríos.
   - `BreakChipSystem` (`spawn_block_shatter_fluid`) aprovecha `BlockDef::density` para cada micro-vóxel: materiales ligeros como madera, follaje y flora (`density < 0.95`) **flotan y oscilan suavemente** en `water_surface_y`, mientras que piedra y tierra (`density >= 0.95`) **se hunden lentamente** bajo arrastre viscoso.
   - Se añaden el flag CLI `--fluid-demo` (para escenarios deterministas como `buoyant-wood`) y la telemetría en vivo `Fluid: <n> active` (más porcentaje sumergido) en el panel `F3`.

## Alternativas consideradas

1. **Simulación de fluidos por partículas SPH / Eulerian MAC grid 3D completa**:
   - *Ventajas*: salpicaduras y vórtices continuos de alta precisión.
   - *Motivo de descarte*: inasumible en CPU/RAM para mundos voxel `32³` de altura `Y = -512..=512` a 60+ FPS; el autómata celular conservativo `0..=80` con cola activa de celdas ofrece vasos comunicantes, desplazamiento de Arquímedes y coste `O(celdas_activas)` (`0` en reposo).
2. **Añadir un segundo tipo de vértice Vulkan (`FluidVertex`) o reconstruir normales por triángulo con `ddx`/`ddy`**:
   - *Ventajas*: campos `float` dedicados sin empaquetado de bits (con `FluidVertex`) o menor código en `mesher.rs` (con `ddx`/`ddy`).
   - *Motivo de descarte*: `ddx`/`ddy` produce facetas y pliegues diagonales visibles por triángulo sobre rampas y cascadas, mientras que un `FluidVertex` nuevo exige mantener otro pipeline layout; calcular normales continuas C⁰ por vértice en `mesher.rs` y empaquetarlas en `bits 3..11` (junto con `flow_vel.xz` en `uv`, `flow_speed` en `bits 13..21` y `depth_norm` en `bits 28..32`, usando capa constante `tiles::WATER = 19.0`) reutiliza el `VoxelVertex` actual con superficies completamente lisas y cero sobrecarga de memoria.
3. **Mantener agua infinita sin conservación de masa (estilo fuente fija clásica)**:
   - *Ventajas*: implementación mínima sin compresión hidrostática.
   - *Motivo de descarte*: impide presas, drenajes, desplazamiento al construir o tubos en U y hace que el agua se sienta decorativa en lugar de un sistema físico real de supervivencia.

## Consecuencias

- **Positivas**:
  - Conservación matemática exacta de masa (`total_fluid_mass()`), vasos comunicantes reales, desplazamiento al colocar bloques y `0` celdas activas cuando el agua descansa.
  - Agua visualmente orgánica y continua: pendientes suaves de 4 esquinas, paredes trapezoidales sin huecos, corriente advectada, espuma en cascadas y transparencia proporcional a la profundidad.
  - Interacción física coherente en todas las escalas: vadeo natural en charcos, natación con corriente en cascadas y micro-vóxeles flotantes o sumergibles según `BlockDef::density`.
  - Cero consumo extra de memoria en chunks secos y 100 % retrocompatibilidad con guardados Zstd existentes vía trailer `b"FLUD"`.
- **Compromisos / Riesgos**:
  - La compresión hidrostática máxima (`+16` sobre `64`) limita la altura de columna de un tubo en U simple antes de saturar, aunque cubre sobradamente canales, sifones y depósitos jugables.
  - Al depender de un solver discreto a `20 Hz`, ráfagas enormes de vaciado o cascadas muy altas requieren mantener presupuestos por tick para preservar tiempos de fotograma estables.
