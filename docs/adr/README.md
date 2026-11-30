# Architecture Decision Records (ADRs) — Tessera & Devand Engine

Este directorio registra las decisiones arquitectónicas relevantes de **Tessera** y **Devand Engine** (`devand.net`) siguiendo el formato **MADR** (*Markdown Any Decision Records*). Cada documento captura el contexto real del proyecto, las alternativas evaluadas, la decisión adoptada con rutas concretas del repositorio y sus consecuencias técnicas medibles.

## Índice maestro

| ID | Título | Estado | Fecha | Crates / Rutas clave |
|---|---|---|---|---|
| [ADR-0001](0001-motor-rust-vulkan-slang-y-portabilidad-macos.md) | Motor Rust + Vulkan 1.3/1.4 + Slang y Portabilidad macOS Apple Silicon | Aceptado | 2026-11-28 | `devand_rhi`, `devand_render`, `shaders/`, `.github/workflows/ci.yml`, `scripts/setup_macos.sh`, `Launch_Tessera.command` |
| [ADR-0002](0002-mundo-vertical-meshing-paralelo-y-bloques-esculpidos.md) | Mundo Vertical `Y = -512..=512`, Meshing Paralelo Rayon y Bloques Esculpidos en Conjunto | Aceptado | 2026-11-28 | `devand_voxel`, `tessera_sim` |
| [ADR-0003](0003-iluminacion-natural-pixel-art-pbr-y-nubes-volumetricas.md) | Pixel Art PBR `32×32` Modular, Iluminación Diurna Natural y Nubes Volumétricas sin Rejilla | Aceptado | 2026-11-28 | `devand_render`, `shaders/`, `devand_voxel/src/mesher.rs` |
| [ADR-0004](0004-audio-procedural-espacial-y-pausa-determinista.md) | Audio Procedural Espacial (`devand_audio`) y Pausa Determinista sin Temblor | Aceptado | 2026-11-28 | `devand_audio`, `devand_physics`, `devand_core`, `tessera_client` |
| [ADR-0005](0005-identidad-visual-gui-aislada-e-intro-devand.md) | Identidad Visual Tessera v2 / Devand v2, GUI Aislada, Intro sin Texto y Explorador Articulado | Aceptado | 2026-11-28 | `tessera_client`, `tessera_launcher`, `devand_render/src/avatar.rs`, `docs/changelog.html` |
| [ADR-0006](0006-sistema-de-skins-y-objetos-texturizados-en-mano.md) | Sistema de Skins `64×64`, Objetos PBR `32×32` en Mano e Iluminación Diurna `3.5:1` | Aceptado | 2026-11-28 | `devand_core`, `devand_render/src/{skin,avatar,atlas}.rs`, `shaders/avatar.slang`, `tessera_launcher`, `tessera_client` |
| [ADR-0007](0007-gui-editorial-y-estudio-de-skins-pixel-a-pixel.md) | GUI Artesanal Tessera v2, Iconos Voxel 3D Isométricos y Estudio de Skins Píxel a Píxel `64×64` | Aceptado | 2026-11-28 | `tessera_client/src/{ui_theme,block_icons,skin_studio,ui,inventory,chat}.rs`, `devand_core`, `devand_render`, `tessera_launcher` |
| [ADR-0008](0008-minimalismo-ui-modos-historia-freeplay-agua-y-rendimiento.md) | Minimalismo UI Anti-Slop, Modos Historia y Freeplay, Agua Celular, Sub-Vóxeles Texturizados y Rendimiento | Aceptado | 2026-11-28 | `devand_core`, `devand_physics`, `devand_voxel`, `tessera_sim`, `devand_render`, `shaders/`, `tessera_client`, `tessera_launcher` |
| [ADR-0009](0009-rediseno-anatomico-personaje-y-mano-primera-persona.md) | Rediseño Anatómico del Personaje 3D, Mano de 5 Dedos en 1ª Persona y Sombreado Limpio de Viewmodel | Aceptado | 2026-11-28 | `devand_render/src/{avatar,skin,renderer}.rs`, `shaders/avatar.slang`, `tessera_client/src/{inventory,main,skin_studio}.rs`, `devand_core` |
| [ADR-0010](0010-propiedades-dureza-de-bloques-micro-fragmentos-colisiones-y-agua.md) | Propiedades Físicas y Dureza de Bloques por Datos, Micro-Fragmentos `4×4×4`, Colisiones Estrictas y Visibilidad del Agua | Aceptado | 2026-11-28 | `devand_voxel`, `devand_physics`, `tessera_sim`, `devand_render/src/chips.rs`, `shaders/water.slang`, `tessera_client` |
| [ADR-0011](0011-hidrodinamica-celular-conservacion-de-masa-superficie-libre-y-flotabilidad.md) | Hidrodinámica Celular Conservativa, Presión Hidrostática, Superficie Libre de 4 Esquinas y Flotabilidad | Aceptado | 2026-11-28 | `devand_voxel/src/{fluid,chunk,storage,world,mesher}.rs`, `tessera_sim`, `devand_physics`, `devand_render/src/chips.rs`, `shaders/water.slang`, `tessera_client` |
| [ADR-0012](0012-atmosfera-aaa-postprocesado-agx-y-motor-musical-adaptativo.md) | Atmósfera AAA, Postprocesado AgX Punchy, Valle Topográfico, Santuario Gótico y Motor Musical Adaptativo | Aceptado | 2026-11-28 | `shaders/{post,common,sky,voxel,clouds,water,particles}.slang`, `devand_render`, `tessera_sim`, `devand_audio`, `tessera_client` |
| [ADR-0013](0013-paridad-windows-macos-escala-de-render-grietas-3d-y-objetos-fisicos.md) | Paridad Windows/macOS, Escala de Renderizado, Grietas 3D Voronoi y Objetos Físicos en el Suelo | Aceptado | 2026-11-29 | `devand_rhi`, `devand_render`, `devand_audio`, `tessera_sim`, `tessera_client`, `tessera_launcher`, `scripts/`, `dev_env.*` |
| [ADR-0014](0014-personajes-hypixel-agua-minecraft-inventario-slots-ids-menu-y-version-0-1-0.md) | Personajes estilo Hypixel, Agua estilo Minecraft, IDs Duales, Inventario por Ranuras, Palos + Hojas, Iluminación L1–L6 y Menú `0.1.0` | Aceptado | 2026-11-29 | `devand_core`, `devand_voxel`, `devand_physics`, `devand_audio`, `devand_render`, `tessera_sim`, `tessera_client`, `shaders/` |

---

## Convenciones y ciclo de vida

- **Numeración**: `NNNN-titulo-descriptivo-en-kebab-case.md` (cuatro dígitos correlativos).
- **Estados permitidos**: `Propuesto` | `Aceptado` | `Reemplazado por ADR-NNNN` | `Obsoleto`.
- **Inmutabilidad histórica**: si una decisión cambia en una versión posterior (como ocurrió al migrar de micro-voxels diminutos de `0.125 m` a bloques arquitectónicos esculpidos en conjunto), se documenta explícitamente la evolución o se crea un nuevo ADR que marque el anterior como reemplazado.

---

## Plantilla rápida para futuros ADRs

```markdown
# ADR-NNNN: Título breve de la decisión

- **Estado**: Propuesto | Aceptado
- **Fecha**: YYYY-MM-DD
- **Crates / Módulos afectados**: `crates/...`, `shaders/...`

## Contexto
Qué problema técnico, visual o de producto motivó esta decisión y qué restricciones reales existían.

## Decisión
Qué arquitectura, contrato o mecanismo se eligió y dónde vive en el código.

## Alternativas consideradas
1. **Alternativa A** — ventajas, inconvenientes y motivo de descarte.
2. **Alternativa B** — ventajas, inconvenientes y motivo de descarte.

## Consecuencias
- **Positivas**: beneficios verificados (incluyendo métricas si aplican).
- **Compromisos / Riesgos**: costes de mantenimiento, límites conocidos o deuda técnica aceptada.
```
