# ADR-0012: Atmósfera AAA, Postprocesado AgX Punchy, Valle Topográfico, Santuario Gótico y Motor Musical Adaptativo

- **Estado**: Aceptado *(evoluciona el postprocesado y cielo de ADR-0003/ADR-0006 y el ecosistema sonoro de ADR-0004)*
- **Fecha**: 2026-11-28
- **Crates / Módulos afectados**: `shaders/{post,common,sky,voxel,clouds,water,particles}.slang`, `crates/devand_render/src/{clouds,uniforms,renderer}.rs`, `crates/devand_voxel/`, `crates/tessera_sim/src/{flat_world,sim}.rs`, `crates/devand_audio/src/{music,mixer,synth,lib}.rs`, `crates/devand_core/src/{config,lib}.rs`, `crates/tessera_client/src/{main,ui}.rs`

## Contexto

Aunque `v0.9.3-alpha` consolidó la hidrodinámica celular y la física de bloques, la auditoría visual y sonora de larga sesión expuso cuatro carencias fundamentales que separaban al prototipo de una presentación verdaderamente cinematográfica e inmersiva:

1. **Lavado cromático y pérdida de contraste en `shaders/post.slang`**:
   - Las matrices `agxMat` y `agxMatInv` cuyas filas suman `1.0` (transformaciones de vector columna) se invocaban como `mul(val, agxMat)` y `mul(val, agxMatInv)` en Slang *row-major*, aplicando la **transpuesta** por error y tiñendo blancos/nubes hacia un tono salmón-púrpura deslavado.
   - Sin el bloque de contraste *AgX Punchy CDL* y con una aproximación `pow(displaySrgb, 2.2)` en lugar de la EOTF exacta IEC 61966-2-1, los tonos medios quedaban cubiertos por un velo grisáceo y el cielo diurno perdía profundidad cerúlea.
2. **Nubes fuera de encuadre horizontal y horizonte plano artificial**:
   - Las capas de nubes quedaban demasiado altas para enmarcar el paisaje en vistas horizontales naturales, y todo el terreno alrededor del claro inicial era una planicie infinita en `y = 16`, delatando un entorno de pruebas en lugar de un valle vivo.
   - El Santuario del claro era un volumen cúbico básico sin silueta arquitectónica reconocible desde el horizonte.
3. **Mundo silencioso a nivel musical y espacial**:
   - `devand_audio` reproducía efectos Foley y una brisa base, pero carecía de banda sonora musical adaptativa, reverberación espacial dependiente del entorno (cueva vs exterior), sonido incremental al picar un bloque antes de romperse (`BlockHit`), fauna ambiental (aves en 3D y grillos nocturnos) y sonido direccional de agua corriente junto al estanque y cascadas.

## Decisión

1. **Corrección matricial AgX, curva *AgX Punchy CDL* y atmósfera AAA (`shaders/{post,common,sky,voxel,clouds,water,particles}.slang`, `devand_render`)**:
   - En `shaders/post.slang` se corrige el orden de multiplicación a **`mul(agxMat, val)`** y **`mul(agxMatInv, val)`**, se restablece la curva cinematográfica ***AgX Punchy CDL*** (potencia de contraste `(1.24, 1.24, 1.26)` + saturación `1.24` devolviendo profundidad aterciopelada a sombras y vitalidad a follaje/madera sin romper los roll-offs HDR) y se reemplaza `pow(..., 2.2)` por la función exacta por tramos **IEC 61966-2-1 sRGB → lineal** (`srgbToLinearChannel`).
   - Se profundiza el cielo Rayleigh/Mie en `common.slang` / `sky.slang` hacia un azul cerúleo limpio hasta las colinas; se sincronizan las nubes volumétricas 3D desde **`y = 94 m`** y en `clouds.slang` se sustituye `evalAerialHazeHDR` por **`evalPhysicalSkyHDR`** con disolución de borde antes del límite de malla (`430 / 550 / 620 m`) para eliminar triángulos cenitales y cortes en el horizonte; en `water.slang` el agua nocturna adopta reflejos **zafiro profundo con destellos ámbar**; y se incorporan **crevice AO reforzado**, **bruma baja de valle**, **rayos crepusculares** y **partículas atmosféricas GPU** (`particles.slang`: polen dorado de día y luciérnagas cálidas de noche, congelables en pausa).
2. **Topografía procedural del valle exterior y Santuario Gótico (`tessera_sim/src/flat_world.rs`, `sim.rs`)**:
   - `terrain_surface_y` preserva intacto el claro inicial jugable (`r <= 28.5 m` en `y = 16`) y eleva progresivamente el anillo exterior del valle en **colinas boscosas, terrazas y crestas calizas hasta `y = 50`** (distribuidas limpiamente en `cy = 0..=1`), creando una cuenca escénica con silueta de horizonte real.
   - El Santuario se rediseña como una **capilla gótica** construida íntegramente con los bloques del catálogo actual (piedra musgosa, vigas de madera, contrafuertes exteriores, pórtico de entrada, **cornisas continuas `STONE_SLAB` sin vigas flotantes** y techo a dos aguas escalonado), conservando la penumbra interior (`sky_light < 0.35`) para realzar las linternas de ámbar.
3. **Motor musical polifónico adaptativo, reverberación de cueva y paisaje sonoro vivo (`devand_audio`, `devand_core`, `tessera_sim`, `tessera_client`)**:
   - Se implementa `MusicEngine` (`crates/devand_audio/src/music.rs`) sintetizando música en tiempo real en Rust puro con **4 instrumentos físicos/armónicos** (*FeltPiano*, *WoodlandHarp*, *WarmStrings* y *StarlightCelesta*) y **5 estados musicales con transiciones suaves** (*Menu*, *Daylight*, *Night*, *Cave* y *Underwater*), controlado por `music_volume` (`default 72%` en `devand_core::config::GameSettings`, deslizador *Music Volume* en `Settings -> Audio` y flag de inspección `--open-audio-settings`).
   - Se integra `StereoReverb`, una **reverberación estéreo Schroeder/FDN** modulada continuamente por `sky_light` (seca al aire libre, profunda y resonante dentro de cuevas y del Santuario).
   - Se enriquece la inmersión ecológica y táctil:
     - Evento **`SimSoundEvent::BlockHit { pos, block, progress }`** emitido durante `step_mining` para golpeo progresivo con aumento sutil de tono/tensión antes de la fractura;
     - **Canto de aves 3D** diurno y **grillos nocturnos** sincronizados con la elevación solar;
     - **Ambiente espacial de agua corriente** (`sample_water_ambience(eye, listener_right)` → `set_water_ambience(prox, flow, pan)`) que panea el murmullo del estanque y cascadas según la orientación de la cámara y se congela en pausa.

## Alternativas consideradas

1. **Corregir el lavado cromático únicamente subiendo saturación en los shaders de terreno/texturas**:
   - *Ventajas*: evitar tocar `post.slang`.
   - *Motivo de descarte*: dejaría intacto el bug real de matriz transpuesta `mul(val, agxMat)` que contaminaba blancos y nubes hacia salmón-púrpura y descalibraba el espacio sRGB; corregir el álgebra de `post.slang` + EOTF IEC 61966-2-1 arregla toda la escena de raíz con coherencia física.
2. **Incluir pistas de música `.ogg` / `.mp3` pregrabadas en `assets/audio/`**:
   - *Ventajas*: producción musical en DAW convencional.
   - *Motivo de descarte*: añade decenas de megabytes binarios al repositorio, dificulta la transición armónica sin cortes entre 5 estados (*Menu* / *Daylight* / *Night* / *Cave* / *Underwater*) y rompe el principio de cero dependencias pesadas del motor `devand_audio`. La síntesis polifónica en tiempo real reacciona instantáneamente a la hora del día, cuevas y sumersión con peso nulo en disco.
3. **Generar montañas aleatorias desde `r = 0` rompiendo el claro de inicio**:
   - *Ventajas*: terreno uniforme sin zona de transición.
   - *Motivo de descarte*: invalidaría las coordenadas reproducibles del claro artesanal (plaza, puente de ruina, estanque hidrodinámico y Santuario) y las pruebas deterministas existentes; acotar el claro a `r <= 28.5 m` y elevar el valle exterior hasta `y = 50` une estabilidad de pruebas con escala panorámica real.

## Consecuencias

- **Positivas (cifras medidas y verificadas en Wave 2b)**:
  - **Compilación y tests**: **11/11** shaders Slang → SPIR-V (`0` errores) y **`141/141` tests** aprobados con `RUSTFLAGS="-D warnings"` (`devand_audio`: 15 | `devand_core`: 8 | `devand_physics`: 20 | `devand_render`: 29 | `devand_rhi`: 4 | `devand_voxel`: 20 | `tessera_client`: 24 | `tessera_launcher`: 6 | `tessera_sim`: 15).
  - **Auditoría visual GPU**: **11/11 capturas `1280×720`** en Vulkan AMD RX 9060 XT inspeccionadas — blancos puros en nubes sin triángulos cenitales ni cortes de malla (`430/550/620 m`), cielo cerúleo vibrante, agua nocturna zafiro profundo con destellos ámbar, colinas hasta `y = 50` y Santuario gótico con cornisas continuas `STONE_SLAB` sin vigas flotantes (`sky_light < 0.35`).
  - **Métricas acústicas (`devand_audio`)**:
    - `MusicEngine` en 5 estados: `Menu` (`rms 0.06839 / peak 0.3619`), `Daylight` (`0.07082 / 0.3035`), `Night` (`0.04666 / 0.2366`), `Cave` (`0.02965 / 0.1867`) y `Underwater` (`0.03789 / 0.2007`), con control `Music Volume` (`default 72%`).
    - `StereoReverb` cola cueva vs cielo abierto: **`ratio = 60.0×`** en cámara aislada y **`41.4×`** extremo-a-extremo en `BlockHit(Stone)`.
    - Flujo espacial de agua: `dry 0.00087` → `calm 0.00678` → `rush 0.01783` (**`pan R/L = 35.3×`**).
- **Compromisos / Riesgos**:
  - El sintetizador musical polifónico y la reverberación Schroeder/FDN añaden trabajo constante en el callback de audio de `cpal`; deben mantenerse 100 % libres de asignaciones dinámicas (*zero-allocation*) y silenciarse limpiamente en pausa y en modo *headless*.
  - Elevar el anillo exterior del valle hasta `y = 50` incrementa el número de bloques sólidos en chunks `cy = 1`, mitigado por el meshing paralelo `rayon` + `MesherScratch` y el frustum culling `Early-Z` ya presentes en el motor.
