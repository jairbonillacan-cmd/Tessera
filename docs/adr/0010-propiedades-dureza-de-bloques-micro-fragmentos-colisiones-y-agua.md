# ADR-0010: Propiedades Físicas y Dureza de Bloques por Datos, Micro-Fragmentos `4×4×4`, Colisiones Estrictas y Visibilidad del Agua

- **Estado**: Aceptado *(evoluciona el sistema de fragmentación y agua de ADR-0008 y el catálogo de bloques de ADR-0002)*
- **Fecha**: 2026-11-28
- **Crates / Módulos afectados**: `crates/devand_voxel/src/{block,mesher}.rs`, `crates/devand_physics/src/{aabb,controller}.rs`, `crates/tessera_sim/src/sim.rs`, `crates/devand_render/src/chips.rs`, `shaders/water.slang`, `crates/tessera_client/src/{main,ui}.rs`, `crates/devand_core/src/lib.rs`

## Contexto

La revisión jugable y visual posterior a `v0.9.1-alpha` detectó cuatro áreas donde la física de bloques, la respuesta táctil y la lectura visual necesitaban rigor sistémico basado en datos reales:

1. **Dureza y comportamiento físico dispersos o poco diferenciados**:
   - Los bloques no declaraban en un único contrato de datos su clase material, dureza, densidad, fricción superficial, restitución de rebote ni resolución de fragmentación; además en `Freeplay` la rotura instantánea eliminaba por completo la sensación de peso entre una flor y un pilar de piedra tallada.
2. **Fragmentos `3×3×3` todavía demasiado grandes y uniformes en compuestos**:
   - La fragmentación previa (`3×3×3`, 27 piezas) producía trozos relativamente gruesos en bloques de `1 m` y no descomponía fielmente los bloques esculpidos (`SubVoxelGrid`) por celda individual con su material y emisión (por ejemplo, que un `LANTERN_POST` soltara simultáneamente piedra, madera y núcleos de ámbar brillante).
3. **Colisiones permisivas al colocar bloques esculpidos y micro-vóxeles**:
   - Un fallo en el chequeo de colocación permitía colocar compuestos esculpidos (`CARVED_PILLAR`, `LANTERN_POST`, `STONE_SLAB`, `TIMBER_BEAM`, `MOSSY_PLINTH`, `BRANCH_CLUSTER`) y micro-vóxeles solapados directamente sobre el cuerpo del jugador, o levantarse (*uncrouch*) atravesando losas a `1.50 m` de altura.
4. **Agua casi invisible en ángulos picados**:
   - Con un `alpha` mínimo de `0.18`, absorción tenue y sin caras laterales/inferiores visibles junto a aire o sub-vóxeles, el estanque llegaba a desaparecer visualmente al mirarlo desde arriba.

## Decisión

1. **Propiedades físicas y dureza por datos en los 26 bloques de `BLOCK_DEFS` (`devand_voxel::block`)**:
   - Se introduce `MaterialClass` (`Air`, `Turf`, `Soil`, `Wood`, `Stone`, `Masonry`, `Foliage`, `Flora`, `Lantern`, `Fluid`) y se amplía `BlockDef` en los **26 bloques** de `BLOCK_DEFS` con: `material`, `hardness_secs`, `density`, `friction`, `restitution`, `shatter_res`, `breakable` y `replaceable`.
   - Tiempos de ruptura escalonados de forma coherente con el material:
     - **Story (`1.0×`)**: flora (`0.06 s–0.12 s`), ramas (`0.24 s`), tierra (`0.34 s`), pasto (`0.40 s`), sendero (`0.46 s`), linterna (`0.50 s`), madera (`0.65 s`), viga (`0.75 s`), losa (`0.85 s`), piedra musgosa (`0.95 s`), plinto (`1.02 s`), piedra (`1.12 s`), pilar (`1.24 s`) y poste de linterna (`1.30 s`).
     - **Freeplay (`0.32×`)**: conserva un ritmo ágil pero preserva la progresión táctil y visual de dureza entre materiales.
   - `crates/tessera_client/src/ui.rs` muestra el anillo circular minimalista de progreso alrededor de la retícula siempre que `mining_progress() > 0.02` tanto en `Story` como en `Freeplay`, y expone en el diagnóstico `F3` el material y dureza del bloque apuntado (p. ej. `Target: Carved Stone Pillar [Masonry · 1.24s]`).
2. **Fragmentación en micro-vóxeles `4×4×4` y descomposición fiel de `SubVoxelGrid` (`devand_render::chips::BreakChipSystem`)**:
   - Se amplía `MAX_ACTIVE_CHIPS` de `512` a **`1536`** para soportar ráfagas simultáneas sin recortar fragmentos prematuramente.
   - **Bloques completos `1 m`**: se fragmentan en una grilla **`4×4×4 = 64` micro-vóxeles** de **`5.0–7.8 cm`** (`half_size = 0.025..0.039 m`, `uv_span = 0.25`) conservando el sub-tile exacto del atlas PBR `32×32` en cada cara.
   - **Bloques esculpidos (`SubVoxelGrid`)**: se fragmentan directamente a partir de sus celdas ocupadas con material y emisión individuales por celda (por ejemplo, `LANTERN_POST` expulsa fragmentos diferenciados de piedra, madera y ámbar brillante).
   - La física de los fragmentos consulta la `restitution` de cada material para el rebote sobre `floor_y` y aplica gravedad aligerada (`0.72×`) a fragmentos de follaje para una caída más orgánica.
3. **Colisiones estrictas y bloqueo anti-solapamiento (`devand_physics` + `tessera_sim`)**:
   - Se unifica la consulta de volúmenes sólidos mediante `BlockId::collect_world_colliders` + `PlayerController::can_place_colliders` con margen de piel de **`2 mm`** (`would_aabbs_overlap_entity`), impidiendo colocar bloques completos, compuestos esculpidos (`CARVED_PILLAR`, `LANTERN_POST`, `STONE_SLAB`, `TIMBER_BEAM`, `MOSSY_PLINTH`, `BRANCH_CLUSTER`) ni micro-vóxeles sobre el cuerpo del jugador.
   - Se protege contra la sobrescritura de bloques no reemplazables (permitiendo reemplazar `WATER` de forma natural), se comprueban colisiones contra troncos de árboles, se bloquea el levantado (`uncrouch`) cuando existe una losa o techo a `1.50 m`, y se añaden `resolve_penetration` junto con fricción superficial derivada de `BlockDef::friction`.
4. **Visibilidad y legibilidad real del agua en todos los ángulos (`devand_voxel::mesher` + `shaders/water.slang`)**:
   - El mallador emite caras laterales e inferiores de agua adyacente a aire o sub-vóxeles (`y_top = 0.86` en superficie libre o `1.0` bajo agua), y el desplazamiento de olas Gerstner queda acotado estrictamente a las caras superiores para evitar costuras o huecos laterales.
   - `shaders/water.slang` dobla el contraste de normales capilares combinado con el atlas `WATER`, recalibra pigmentos turquesa-cerúleo (`shallowBedDay` / `deepColDay`), aplica Fresnel `0.11 + 0.89 * (1 - ndotv)^3.8` y eleva el rango de opacidad a **`alpha = 0.48..=0.92`**, logrando agua inmediatamente legible incluso en vista cenital picada sin perder claridad subacuática.

## Alternativas consideradas

1. **Mantener tablas separadas de dureza en `tessera_sim`, fricción en `devand_physics` y rebote en `devand_render`**:
   - *Ventajas*: menor acoplamiento inicial al estructurar `BlockDef`.
   - *Motivo de descarte*: cualquier nuevo bloque o ajuste de balance exigiría editar tres crates y derivaría en inconsistencias; centralizar las propiedades físicas en `devand_voxel::block::BLOCK_DEFS` establece una única fuente de verdad compartida por simulación, físicas, render y HUD `F3`.
2. **Mantener la rotura instantánea (`0.0 s`) en `Freeplay`**:
   - *Ventajas*: demolición ligeramente más rápida.
   - *Motivo de descarte*: ocultaba el nuevo sistema de dureza diferenciada y el anillo de progreso en el modo creativo por defecto, además de provocar roturas accidentales al hacer clic; el multiplicador `0.32×` mantiene agilidad sin perder tacto físico.
3. **Forzar el agua opaca (`alpha = 1.0`) o añadir un plano extra de color plano para hacerla visible**:
   - *Ventajas*: visibilidad garantizada desde cualquier ángulo.
   - *Motivo de descarte*: destruye la transparencia hacia el fondo del estanque, los pilotes sumergidos y las linternas subacuáticas; combinar caras laterales/inferiores en el mesher con `alpha = 0.48..=0.92`, pigmentos turquesa-cerúleo y Fresnel calibrado preserva simultáneamente visibilidad en superficie y profundidad sumergida.

## Consecuencias

- **Positivas**:
  - Cada uno de los 26 bloques tiene identidad física coherente (dureza, fricción al caminar, rebote y resolución de fragmentos) reflejada tanto en el gameplay como en el diagnóstico `F3`.
  - Explosiones de ruptura mucho más finas y materiales (`64` micro-vóxeles de `5.0–7.8 cm` y celdas heterogéneas reales en compuestos esculpidos como `LANTERN_POST`).
  - Eliminación total de auto-solapamientos al construir con compuestos/micro-vóxeles y de atravesar losas al dejar de agacharse.
  - Estanques y cascadas claramente legibles desde ángulos picados y rasantes manteniendo la experiencia subacuática.
- **Compromisos / Riesgos**:
  - Subir `MAX_ACTIVE_CHIPS` de `512` a `1536` con `64` fragmentos por bloque incrementa el presupuesto de vértices dinámicos en ráfagas muy intensas; sigue contenido dentro del buffer de avatar/chips existente, pero conviene vigilar el tope si en el futuro se añaden explosiones masivas en área.
  - El margen de piel de `2 mm` y `resolve_penetration` endurecen la precisión del posicionamiento: pruebas unitarias continuas en `devand_physics` y `tessera_sim` deben cubrir tanto bloques completos como losas y compuestos.
