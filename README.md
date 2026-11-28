# Tessera — Devand Engine

Next-generation voxel survival game (**Tessera**) and custom Rust + Vulkan 1.3/1.4 engine (**Devand Engine**) by **Devand** (`devand.net`).

---

## Highlights

- **Pure Rust + Vulkan 1.3/1.4 Renderer (`ash` + `gpu-allocator`)** using **Dynamic Rendering** & **Synchronization2**
- **Slang Shaders (`shaders/*.slang`)** compiled to SPIR-V 1.5
- **Linear HDR 16-bit (`R16G16B16A16_SFLOAT`) + 4× MSAA** pipeline
- **3-Channel PBR `Texture2DArray`** (Albedo sRGB, Tangent-Space Normal Map, Roughness/Metallic/Micro-AO/Emissive) with **16× Hardware Anisotropic Filtering** and gamma-accurate / linear mipmaps
- **Physically-Based Atmosphere**: Rayleigh + Mie + Ozone scattering, HDR solar disk & corona, moon, cirrus streaks, stars, **12-step shadow-mapped Volumetric Sun Shafts (God Rays)**, and **Dynamic Day / Night Cycle**
- **Real 3D Volumetric Clouds** synchronized 1:1 with projected terrain cloud shadows
- **2-Cascade 2048² Directional Shadow Maps** with 16-tap rotated Poisson soft filtering
- **3D Propagated Skylight (BFS)** + real-time warm dynamic point lights (placed & held **Amber Lanterns**)
- **Animated Reflective Woodland Water** with Schlick Fresnel, 3-octave capillary ripples, GGX sun glints & caustics
- **5-Level Dual-Kawase HDR Bloom**, Contrast Adaptive Sharpening (CAS), and **AgX Punchy Filmic Tone Mapping**
- **GPU Procedural Atmospheric Particles** (sunlit dust motes & twilight fireflies via `SV_VertexID`)
- **Non-1×1×1 World & Sub-Voxels**: `32³` palette-compressed chunks, parallel `rayon` Binary Greedy Meshing, `0.25 m` sub-voxel clusters, sculpted gnarled oaks / slender birches / pines, swaying grass tufts, ferns, bluebells & mushrooms, and `zstd` chunk persistence
- **60 Hz Fixed-Timestep Swept-AABB Physics (`hecs` ECS)** with render interpolation, coyote time, jump buffering, sneak edge-lock, flying, and 4 cameras (**First Person**, **Third Person Back**, **Third Person Front**, **Isometric**) + articulated animated explorer character
- **Native Rust GPU Launcher (`iced` 0.14)** + **Devand Intro Animation** + **`egui` HUD & full `F3` Diagnostics** (live FPS, 1% Low, 120-frame frametime graph, Vulkan hardware GPU timestamps, unlocked Max FPS & rebindable controls)

---

## Workspace Architecture

| Crate | Role |
|---|---|
| `crates/devand_core` | Engine config (`settings.ron`), CLI launch options, paths, i18n, fixed timestep & frame metrics |
| `crates/devand_voxel` | `32³` palette chunks, 3D skylight BFS, parallel `rayon` greedy/sub-voxel/water mesher, sculpted trees/flora, DDA raycast & `zstd` storage |
| `crates/devand_physics` | 60 Hz Swept-AABB character controller, step-up, sneak edge-lock & 4-mode camera rig |
| `crates/devand_rhi` | Vulkan 1.3/1.4 device/swapchain, `gpu-allocator` buffers/images, HDR targets, PNG screenshot readback & Slang compiler bridge |
| `crates/devand_render` | Full HDR PBR renderer, PBR texture generator, 3D clouds, articulated avatar, bloom/AgX post-processing & `egui` Vulkan pass |
| `crates/tessera_sim` | Authoritative 60 Hz simulation (`hecs` ECS), woodland flat playground, pond, sanctuary & chunk streaming/unloading |
| `crates/tessera_client` | Native `winit` + Vulkan game client, Devand intro, menus, rebindable controls, `F2` screenshots & `F3` telemetry |
| `crates/tessera_launcher` | Native Rust GPU-accelerated launcher (`iced`) with world manager, settings & live console |

---

## Building & Running

### Prerequisites
- **Rust** (stable toolchain)
- **Vulkan 1.3+ GPU driver**
- **Slang compiler (`slangc`)**: either install the [LunarG Vulkan SDK](https://vulkan.lunarg.com/) (which bundles `slangc`) or extract a portable Slang release into `tools/slang/bin/slangc.exe`

### Build & Launch
```bash
cargo build --workspace
```

- On Windows, double-click **`Launch Tessera.bat`** (or run `cargo run -p tessera_launcher`).
- To launch the game client directly:
```bash
cargo run -p tessera_client
```

### Default Controls
- `W A S D` — Move | `Space` — Jump | `Ctrl` — Sprint | `Shift` — Sneak (edge-lock) | `F` — Toggle Fly
- `Left Click` / `Right Click` — Break / Place block | `1–6` or Scroll — Hotbar
- `C` / `F5` — Cycle Camera (First Person / 3rd Person Back / 3rd Person Front / Isometric)
- `F3` — Diagnostic HUD & live Atmosphere / Bloom / Day-Night / Max FPS tuning
- `F2` — Save PNG screenshot to `screenshots/` | `F1` — Hide HUD | `F11` — Fullscreen | `Esc` — Pause / Controls
