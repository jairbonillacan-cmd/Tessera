# ADR-0002: Mundo Vertical `Y = -512..=512`, Meshing Paralelo Rayon y Bloques Esculpidos en Conjunto

- **Estado**: Aceptado
- **Fecha**: 2026-11-28
- **Crates / Módulos afectados**: `crates/devand_voxel/src/{block,chunk,flora,mesher,micro,raycast,world}.rs`, `crates/tessera_sim/src/{flat_world,sim}.rs`

## Contexto

Tessera busca un mundo voxel profundo tanto hacia el cielo como hacia el subsuelo, con bosques orgánicos, flora rompible y arquitectura detallada, sin sacrificar velocidad de generación ni fluidez al editar bloques o volar rápido (`35 m/s`).

La evolución práctica reveló cuatro problemas reales que exigieron decisiones estructurales:
1. Un techo en `Y = 511` resultaba inconsistente con la especificación vertical `±512` (los jugadores topaban un bloque antes del límite anunciado).
2. Generar y remallar chunks en serie provocaba picos de latencia al iniciar mundos o durante el vuelo turbo, y cada llamada a `LocalSkyField::compute` + AO ejecutaba ~67,000 búsquedas en `HashMap` por chunk.
3. Romper una sola hoja o rama reconstruía la malla global de props del mundo y clonaba el mapa completo de árboles, produciendo tirones severos.
4. En `v0.2.0-alpha` se probó exponer 5 ítems diminutos de micro-voxels de `0.125 m` (`MICRO_STONE`, `MICRO_OAK`, `MICRO_BRICK`, `MICRO_AMBER`, `MICRO_MOSS`) en el inventario. En pruebas reales de juego, construir y destruir cubitos de `1/8 m` uno a uno resultó tedioso y visualmente desconectado de la escala de supervivencia de Tessera.

## Decisión

1. **Chunks `32³` con paleta, persistencia Zstd y rango vertical inclusivo `Y = -512..=512`**:
   - Cada chunk almacena `32×32×32` voxeles mediante paleta compacta y se serializa comprimido con `zstd`.
   - En `crates/tessera_sim/src/flat_world.rs` y `sim.rs`, los límites quedan fijados en `WORLD_MIN_Y = -512`, `WORLD_MAX_Y = 512`, `WORLD_MIN_CHUNK_Y = -16` y `WORLD_MAX_CHUNK_Y = 16`, permitiendo colocar y romper bloques hasta `Y = 512` inclusive (y protegiendo el lecho irrompible en `Y = -512`).
2. **Streaming y Binary Greedy Meshing en paralelo con `rayon` + `ChunkNeighborhood` (`3×3×3`)**:
   - `stream_chunks_around_player` paraleliza la carga desde disco (`load_chunk_zstd`) y la generación procedural (`generate_flat_chunk`) cuando entran `>= 4` chunks simultáneos, insertándolos con `VoxelWorld::insert_chunks_batch`.
   - `mesh_chunk` (`crates/devand_voxel/src/mesher.rs`) construye una única caché `3×3×3` de referencias a chunks vecinos (`ChunkNeighborhood` vía `BlockSampler::get_chunk`) eliminando ~67,000 búsquedas en `HashMap` por chunk y omitiendo escaneos verticales cuando las columnas superiores están vacías.
   - `VoxelWorld` rastrea `dirty_chunks: HashSet<IVec3>` para salir en `O(1)` en frames limpios, y `TesseraSim::take_dirty_meshes(Option<usize>)` aplica un presupuesto acotado (`Some(14)` en juego activo; `None` al precargar) para evitar tirones durante el vuelo rápido.
3. **Particionado espacial con caché para árboles (`0.25 m`) y flora de suelo**:
   - `crates/devand_voxel/src/flora.rs` agrupa árboles y vegetación de suelo (hierba, helechos, campanillas, hongos rojos) en cubetas espaciales (`4×4×4 m` / por árbol y columna) con porciones de malla en caché e índices de raycast `O(1)`.
   - Al destruir una rama, hoja o planta solo se remalla su cubeta local; además `prune_orphan_foliage()` garantiza cero voxeles de follaje flotantes al construir las copas con raíces ensanchadas.
4. **Bloques arquitectónicos esculpidos que se rompen en conjunto (en lugar de micro-voxels diminutos de `0.125 m` en inventario)**:
   - Se retiran `MICRO_STONE`, `MICRO_OAK`, `MICRO_BRICK`, `MICRO_AMBER` y `MICRO_MOSS` de `ALL_INVENTORY_ITEMS` y `DEFAULT_HOTBAR_9` (manteniendo la infraestructura `micro.rs` y constantes heredadas sin romper compatibilidad).
   - Se introducen 5 bloques compuestos esculpidos de escala arquitectónica (`0.25 m–0.5 m` dentro de la huella de `1 m`, `BlockId::is_composite() == true`, **se colocan y se rompen completos en un solo clic**):
     - `CARVED_PILLAR` (*Carved Stone Pillar*)
     - `LANTERN_POST` (*Stone Lantern Post*, con núcleo emisivo y luz puntual real)
     - `TIMBER_BEAM` (*Timber Crossbeam*)
     - `STONE_SLAB` (*Carved Stone Slab*, escalón transitable de `0.50 m`)
     - `MOSSY_PLINTH` (*Mossy Ruin Plinth*)
   - El catálogo estable permanece en **18 ítems** (`ALL_INVENTORY_ITEMS`), priorizando el pulido visual y constructivo sobre la inflación de bloques.

## Alternativas consideradas

1. **Mantener la construcción libre en micro-voxels de `0.125 m` como mecánica principal**:
   - *Ventajas*: libertad escultórica máxima a escala diminuta.
   - *Motivo de descarte*: ritmo de construcción demasiado lento para un juego de supervivencia voxel, complejidad excesiva de colisiones/selección en combate o exploración, y dirección explícita de producto hacia piezas esculpidas más grandes que se rompan en conjunto.
2. **Chunks de `16³` en lugar de `32³`**:
   - *Ventajas*: menor coste por remallado individual.
   - *Motivo de descarte*: `8×` más llamadas de dibujo y mayor sobrecarga de bordes en un mundo de `1024` bloques de altura (`Y = -512..=512`). Con `ChunkNeighborhood` + `rayon`, `32³` logra `~0.33 ms/chunk` con menos draw calls.
3. **Remallado global incremental de `PropMeshData` en un hilo en segundo plano**:
   - *Ventajas*: no bloquea el hilo principal.
   - *Motivo de descarte*: introduce latencia visual de varios frames entre el clic y la desaparición de la hoja/flor; el particionado por cubetas locales resuelve la rotura síncronamente en `< 0.1 ms` con respuesta inmediata.

## Consecuencias

- **Positivas**:
  - **5.5×–5.8× de aceleración** verificada en meshing paralelo (`63.66 ms` → `11.22–11.30 ms` en 36 chunks detallados `32³` con paridad exacta vértice a vértice; `52` chunks en `17.36–17.68 ms`, ~`0.33 ms/chunk`).
  - Destrucción instantánea medida por debajo de `0.55 ms` incluso en bosques completos (`0.044 ms` por célula de árbol y `0.003 ms` por planta en `devand_voxel`).
  - Construcción ágil y arquitectónicamente rica mediante piezas esculpidas de 1 clic (`CARVED_PILLAR`, `LANTERN_POST`, `TIMBER_BEAM`, `STONE_SLAB`, `MOSSY_PLINTH`) y techo constructivo exacto en `Y = 512`.
- **Compromisos / Riesgos**:
  - La capa dispersa `micro.rs` permanece compilada por compatibilidad hacia atrás aunque ya no esté expuesta en `ALL_INVENTORY_ITEMS`; conviene decidir en una fase futura si se reutiliza para desgaste/talla especializada o se retira definitivamente.
