# ADR-0009: Rediseño Anatómico del Personaje 3D, Mano de 5 Dedos en 1ª Persona y Sombreado Limpio de Viewmodel

- **Estado**: Aceptado *(refina la anatomía de personaje, skin y viewmodel de ADR-0006)*
- **Fecha**: 2026-11-28
- **Crates / Módulos afectados**: `crates/devand_render/src/{avatar,skin,renderer}.rs`, `shaders/avatar.slang`, `crates/tessera_client/src/{inventory,main,skin_studio}.rs`, `crates/devand_core/src/lib.rs`

## Contexto

La auditoría visual en 29 capturas de `v0.9.0-alpha` dejó en evidencia cuatro defectos anatómicos y de sombreado que restaban credibilidad al personaje jugable tanto en 1ª como en 3ª persona:

1. **Mano en 1ª persona con silueta de «pinza» y agarres imperfectos**:
   - El brazo lucía como un tubo fino rematado por dos bloques marrones en `TINT_LEATHER` que recordaban una pinza; el antebrazo llegaba a tapar el vidrio luminoso del Farol Ámbar, la flora botánica flotaba junto al brazo y al sostener cubos solo asomaba una esquina poco natural.
   - Además, en Modo `Story` una ranura agotada o vacía podía mostrar un bloque fantasma en vez de la mano vacía real, y en `Freeplay` faltaba un gesto rápido para vaciar un slot de la hotbar.
2. **Rostro sucio y ruido de ajedrez en `skin.rs`**:
   - El rostro `8×8` tenía un bloque marrón `2×2` bajo los ojos que se leía como mancha u hocico, `show_glasses == true` pintaba píxeles marrones directamente sobre `HEAD_FRONT` ensuciando los ojos debajo de las gafas 3D, `EyeStyle::Determined` tapaba el iris en `dy = 4`, el pelo/bufanda/mochila usaban patrones de tablero de ajedrez (`% 2`, `% 3`), y las manos en `paint_arm` / `GLOVE_PALM` estaban cubiertas de cuero oscuro que parecía un muñón.
3. **Personaje en 3ª persona rígido y con hueco en la cadera**:
   - En reposo la postura era excesivamente simétrica, existía un hueco visible entre torso y muslos, faltaban detalles 3D clave (faldón/cinturón con hebilla, orejas, cejas, vueltas de bota y gafas delgadas) y `HairStyle::Spiky` usaba 5 cubos pesados en lugar de mechones afilados.
4. **Bandas dentadas de sombra en el viewmodel en 1ª persona**:
   - Aunque el viewmodel se dibuja en rango de profundidad de primer plano (`fp_viewport`), `shaders/avatar.slang` seguía muestreando `uShadowNear` por vértice en `inp.worldPos` muy cerca de la cámara, generando franjas dentadas sobre la manga y los dedos.

## Decisión

1. **Mano anatómica de 5 dedos en 1ª persona y 4 agarres sin penetración ni oclusión (`crates/devand_render/src/avatar.rs`)**:
   - Se rediseña `push_ergonomic_fp_arm_and_hand` + `build_first_person_item_in_basis` empleando **`TINT_MATTE`** sobre toda la piel (nunca `TINT_LEATHER` en palma o dedos):
     - Manga sólida con puño doblado 3D (`R_ARM_*` filas `0..5`), brazalete corto de cuero 3D en muñeca (`TINT_LEATHER`) con remache 3D de bronce (`COL_BRONCE_SOLID`), palma esculpida ancha en tono piel mapeada a `regions::GLOVE_PALM`, **4 dedos individuales articulados en 2 falanges** y **pulgar oponible**.
     - Los 4 modos de agarre quedan calibrados geométricamente con **cero penetración** en cubos/losas/compuestos, **cero oclusión** del cristal del Farol Ámbar (sostenido desde el asa superior) y **cero flotación** en flora botánica (sujeta limpiamente por el tallo).
2. **Textura `skin.rs` limpia, cálida y libre de ruido de ajedrez (`crates/devand_render/src/skin.rs`)**:
   - **Rostro `8×8` limpio**: se elimina el bloque marrón `2×2` en `dy = 5..=6`, dejando un puente nasal sutil, boca cálida natural, mejillas suaves, iris visible en `EyeStyle::Determined` y **cero píxeles de gafas pintados sobre `HEAD_FRONT` / `HEAD_LEFT` / `HEAD_RIGHT`** cuando `show_glasses == true` (delegando exclusivamente en las gafas 3D delgadas de `avatar.rs`).
   - **Adiós al dithering `% 2` / `% 3`**: mechones verticales direccionales suaves en cabello y trama tejida limpia en `SCARF_WEAVE` y `BACKPACK_*`.
   - **Manos descubiertas cálidas + brazalete corto**: `paint_arm` coloca la manga (`dy = 0..=4`), vuelta de puño (`dy = 5`), brazalete corto de cuero con detalle de bronce (`dy = 6..=7`) y mano/dedos en tono piel cálido (`dy = 8..=11`); `GLOVE_PALM` (`8×8` en `(8, 32)`) se pinta como palma humana cálida con eminencia tenar y pliegues suaves.
3. **Volúmenes 3D y postura *contrapposto* en 3ª persona (`crates/devand_render/src/avatar.rs`)**:
   - Postura ***contrapposto* natural en reposo** (`ground_weight > 0.5 && gait_unit < 0.15 && !sneak_active`) con leve giro relajado de cadera/torso, ligera flexión de una pierna manteniendo **ambas suelas plantadas exactamente en `y = 0.0`** y codos suaves.
   - Nuevos volúmenes 3D sin superar el techo de `6,000` vértices (dentro de `AVATAR_MAX_VERTICES = 12,288`): faldón/cinturón 3D en cadera cerrando el hueco torso-piernas con hebilla frontal de bronce, muslos ligeramente más proporcionados, vueltas 3D de botas, brazalete en muñeca, manos 3D expresivas en `TINT_MATTE`, orejas 3D, cejas 3D finas, gafas 3D delgadas (`0.011 m`) que no tapan pupilas y `HairStyle::Spiky` esculpido en **7 mechones biselados en capas**.
4. **Sombreado sin bandas en el viewmodel (`crates/devand_render/src/renderer.rs`, `shaders/avatar.slang`)**:
   - `renderer.rs` pasa `ChunkPush { chunk_origin: [0.0, 0.0, 0.0, is_fp_held_item] }` por *push constants* sobre `self.scene_layout` antes de `cmd_draw` y afina `fp_viewport.max_depth = 0.02` para máxima precisión sin *clipping* contra paredes.
   - En `shaders/avatar.slang`, cuando `isFirstPerson` (`uPush.chunkOrigin.w > 0.5`), la sombra del mundo (`geomShadow`) se evalúa suavemente en la posición del jugador (`uFrame.cameraPos.xyz - float3(0.0, 0.25, 0.0)`) con normal suavizada hacia la luz, **eliminando al 100 % las franjas dentadas** sin perder oscurecimiento bajo árboles ni puentes; se suma difusión *half-Lambert* suave (`(dot(N, L) + 0.30) / 1.30`) y un relleno sutil desde cámara condicionado por `skyAmbGate` para revelar las 2 falanges de cada dedo y las orejas 3D manteniendo cuevas cerradas en negro absoluto (`playerSky == 0`).
5. **Mano vacía real en `Story` y `Freeplay` + vista 3/4 en Skin Studio (`inventory.rs`, `main.rs`, `skin_studio.rs`)**:
   - `InventoryState::effective_held_block(selected_slot)` devuelve `BlockId::AIR` si el slot está vacío o sin unidades en `Story`, conectando render en 1ª/3ª persona, luz del farol y colocación.
   - Clic derecho sobre un slot de la hotbar en el modal de Inventario vacía la ranura (`BlockId::AIR`) para mostrar la mano desnuda también en `Freeplay`, junto con soporte CLI `--hold-block air|empty`.
   - `skin_studio.rs` arranca en ángulo 3/4 (`turntable_yaw = 0.24`) luciendo orejas, cejas, faldón 3D y manos desde el primer frame, con marca de demostración limpia en pómulo en lugar de la frente.

## Alternativas consideradas

1. **Usar `bias` agresivo en `uShadowNear` globalmente para esconder las bandas del viewmodel**:
   - *Ventajas*: no requiere enviar `ChunkPush` al shader de avatar.
   - *Motivo de descarte*: introduce *peter-panning* y despega las sombras del mundo y del personaje en 3ª persona; separar la muestra de sombra exclusivamente mediante `isFirstPerson` resuelve el artefacto del viewmodel sin degradar un solo píxel de las sombras del terreno.
2. **Mantener manos enguantadas en cuero oscuro en `skin.rs` cambiando solo la geometría de los dedos**:
   - *Ventajas*: menor cambio en la paleta de piel.
   - *Motivo de descarte*: el cuero oscuro a baja luminancia fundía los 4 dedos en una masa marrón poco legible; pasar a mano humana cálida en `TINT_MATTE` con brazalete corto de cuero y difusión *half-Lambert* hace legibles cada dedo y articulación a primera vista.
3. **Añadir un segundo pipeline separado para la mano en 1ª persona**:
   - *Ventajas*: shaders físicamente independientes.
   - *Motivo de descarte*: duplica configuración de descriptor sets (`uSkinTex` + `uAlbedoArray`/`uNormalArray`/`uMaterialArray`) y estado Vulkan; un único float en `ChunkPush` ya soportado por `self.scene_layout` resuelve ambos casos en el mismo pipeline de 52 bytes (ADR-0006).

## Consecuencias

- **Positivas**:
  - Mano en 1ª persona claramente reconocible con 5 dedos articulados, palma cálida y 4 agarres limpios (mano vacía real, cubos/compuestos sin penetración, Farol Ámbar sin oclusión y flora sin flotación).
  - Cero bandas dentadas de sombra en manga y dedos, conservando oscurecimiento natural bajo techos y negro absoluto en cuevas cerradas.
  - Personaje en 3ª persona más expresivo y sólido (rostro limpio sin mancha ni ajedrez, *contrapposto* plantado a `y = 0.0`, faldón/cinturón 3D, orejas, cejas, gafas finas y `Spiky` en capas).
- **Compromisos / Riesgos**:
  - Mayor detalle anatómico aumenta el recuento de vértices del avatar y la mano, aunque permanece holgadamente bajo el límite `<= 6,000` (y buffer `12,288`), vigilado por pruebas unitarias en `avatar.rs` (suelas en `y = 0`, visibilidad en `±89°` y cero penetración de los 5 dedos).
  - La bandera `isFirstPerson` en `uPush.chunkOrigin.w` obliga a que `renderer.rs` envíe siempre `ChunkPush` antes de dibujar `avatar_vbuf` (tanto en 1ª como en 3ª persona) para evitar valores residuales de draws previos.
