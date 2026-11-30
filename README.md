# Tessera — Devand Engine

Next-generation voxel survival game (**Tessera**) and custom Rust + Vulkan 1.3/1.4 engine (**Devand Engine**) by **Devand** (`devand.net`).

---

## Highlights

- **Pure Rust + Vulkan 1.3/1.4 Renderer (`ash` + `gpu-allocator`)** using **Dynamic Rendering** & **Synchronization2**, portable across **Windows** and **macOS Apple Silicon (M1–M4 via MoltenVK)**
- **Slang Shaders (`shaders/*.slang`)** compiled to SPIR-V 1.5
- **Linear HDR 16-bit (`R16G16B16A16_SFLOAT`) + 4× MSAA & Decoupled Render Scale (`45%–100%`)** pipeline with full **Quality Presets** (`Low`, `Medium`, `High`, `Ultra`, `Custom`), Shader/Shadow/Cloud tiers, **4–20 chunk** Render Distance, and unlocked FPS support (`FRAMES_IN_FLIGHT = 3`)
- **Artisanal 32×32 3-Channel PBR `Texture2DArray`** (Albedo sRGB, Height-Derived Tangent-Space Normal Map, Roughness/Metallic/Micro-AO/Emissive) with **16× Hardware Anisotropic Filtering** and 6 mip levels
- **Physically-Based Atmosphere**: Rayleigh + Mie + Ozone scattering, HDR solar disk & corona, moon, cirrus streaks, stars, **12-step shadow-mapped Volumetric Sun Shafts (God Rays)**, sunlit aerial haze, and **Dynamic Day / Night Cycle**
- **Real 3D Volumetric Clouds (3 Altitude Decks)** built with 2D greedy merging, synchronized 1:1 with projected terrain cloud shadows and inside-cloud volumetric mist
- **2-Cascade 2048² Directional Shadow Maps** with tight light-space frustum culling, 16-tap rotated Poisson soft filtering & warm sunlit Ground-Bounce GI
- **3D Propagated Skylight (BFS)** with true pitch-black sealed underground caves (`Y = -512..=512`) + real-time warm dynamic point lights (**Amber Lantern** & **Stone Lantern Post**)
- **Animated Reflective Woodland Water & Underwater Vision** with Schlick Fresnel, 3-octave capillary ripples, shoreline wetness gloss, GGX sun glints, underwater caustics & turquoise volumetric fog
- **5-Level Dual-Kawase HDR Bloom**, Contrast Adaptive Sharpening (CAS), and **AgX Punchy Filmic Tone Mapping**
- **Procedural 3D Spatial Audio (`devand_audio` / `cpal`)**: 32-voice organic Foley synthesis per block material, footsteps, jumping/landing, swimming splashes, live 460 Hz underwater low-pass filter, and true pause freeze
- **World, Flora & Sculpted Architectural Blocks**: `32³` palette-compressed chunks, parallel `rayon` Binary Greedy Meshing (**5.6× speedup**), sculpted breakable `0.25 m` trees & flora, whole-unit sculpted architectural blocks (`Carved Stone Pillar`, `Stone Lantern Post`, `Timber Crossbeam`, `Carved Stone Slab`, `Mossy Ruin Plinth`), and `zstd` chunk persistence
- **60 Hz Fixed-Timestep Swept-AABB Physics (`hecs` ECS)** with render interpolation, true zero-tremor pause, smooth walking, swimming/buoyancy, sprint-flying (`~2.6×` + dynamic FOV), continuous block placement, and 4 cameras (**First Person**, **Third Person Back**, **Third Person Front**, **Isometric**) + articulated explorer & 1:1 3D held models
- **Native Rust GPU Launcher (`iced` 0.14)** with local version selection, quality presets, audio settings, searchable **Release News** & live console + **`egui` HUD, Full Inventory (`E`), Chat (`T`/`/`), & `F3` Diagnostics**

---

## Workspace Architecture

| Crate | Role |
|---|---|
| `crates/devand_core` | Engine config (`settings.ron`), quality presets, CLI launch options, paths, i18n, fixed timestep & frame metrics |
| `crates/devand_audio` | Pure-Rust 32-voice procedural 3D spatial Foley audio engine (`cpal`) with underwater LPF & pause freeze |
| `crates/devand_voxel` | `32³` palette chunks, 3D skylight BFS, parallel `rayon` greedy/composite/water mesher, sculpted trees/flora, DDA raycast & `zstd` storage |
| `crates/devand_physics` | 60 Hz Swept-AABB character controller, swimming/buoyancy, sprint-flying, sneak edge-lock & orthonormal 4-mode camera rig |
| `crates/devand_rhi` | Cross-platform Vulkan 1.3/1.4 + MoltenVK device/swapchain, `gpu-allocator` buffers/images, HDR targets, PNG screenshot readback & Slang compiler bridge |
| `crates/devand_render` | Full HDR PBR renderer, 32×32 PBR atlas generator, 3D greedy clouds, 3D held models, PBR break chips, bloom/AgX post-processing & `egui` Vulkan pass |
| `crates/tessera_sim` | Authoritative 60 Hz simulation (`hecs` ECS), `Y = -512..=512` woodland world, pond, sculpted showcase, sound/chip event bus & parallel chunk streaming |
| `crates/tessera_client` | Native `winit` + Vulkan game client, Devand intro, isolated Main Menu, 9-slot hotbar & Inventory (`E`), chat (`T`/`/`), rebindable controls, `F2` screenshots & `F3` telemetry |
| `crates/tessera_launcher` | Native Rust GPU-accelerated launcher (`iced`) with local installations, quality presets, audio settings, release news, and live console |

---

## Building & Running

### Windows
Tessera runs natively on Windows through **Vulkan 1.3/1.4** with 4× MSAA HDR rendering, decoupled `Render Scale`, Windows Precision Touchpad scroll accumulation, and a zero-console GUI launcher (`Launch Tessera.exe`):

1. **Bootstrap & build with one command in PowerShell**:
   ```powershell
   .\scripts\setup_windows.ps1
   ```
   *(Automatically detects or installs Rust + portable `slangc.exe` into `tools/`, compiles all 11 Slang shaders, runs workspace tests, builds release binaries, and generates **`Launch Tessera.exe`** + **`Jugar Tessera.lnk`**; pass `--debug`, `--skip-tests`, or `--self-contained` as needed.)*
2. **Develop from PowerShell / CMD**:
   - Activate the workspace environment: `. .\dev_env.ps1` (or run one-off commands with `.\dev_env.ps1 cargo test --workspace`; CMD users can call `dev_env.bat`).
   - Recompile all 11 Slang shaders anytime: `.\scripts\compile_shaders.ps1`.
3. **Launch Tessera**:
   - Double-click **`Launch Tessera.exe`**, **`Jugar Tessera.lnk`**, or **`Launch Tessera.bat`** (no console flash), or run `cargo run -p tessera_launcher` / `cargo run -p tessera_client`.

### macOS (Apple Silicon M1–M4)
Tessera runs natively on Apple Silicon Macs (`arm64`) through **Vulkan 1.3+ / MoltenVK** with Retina 2× HiDPI scaling, smooth trackpad hotbar scrolling, and a **100% self-contained local development toolchain** under `tools/` (Rust/Cargo, `rust-analyzer`, Slang, Vulkan 1.4 / MoltenVK, validation layers, and SPIR-V tools):

1. **Install Xcode Command Line Tools** (only system prerequisite):
   ```bash
   xcode-select --install
   ```
2. **Bootstrap & build everything locally inside `tools/`** (no global `~/.cargo`, `~/.rustup`, or system Vulkan SDK required):
   ```bash
   ./scripts/setup_macos.sh
   ```
   *(Pass `--debug` for faster debug builds or `--skip-tests` to skip tests.)*
3. **Develop from Terminal or IDE**:
   - Activate the local toolchain in your shell: `source ./dev_env.sh` (or run one-off commands with `./dev_env.sh cargo test --workspace`).
   - Recompile all 11 Slang shaders anytime: `./scripts/compile_shaders.sh`.
   - Opening the folder in VS Code / Cursor / Antigravity automatically picks up `tools/` via `.vscode/settings.json`.
4. **Launch Tessera**:
   - Double-click **`Tessera.app`** or **`Launch_Tessera.command`** straight from Finder (or run `open ./Tessera.app`). Deleting the Tessera folder cleanly removes the project and all local tools.

### Choosing a game version

Select a version on **Play** and start the game. Choose or create your world from that version's main menu.

To add a build you already have, open **Versions**, enter the absolute path to the folder containing `tessera_client` (`tessera_client.exe` on Windows), `assets/` and `shaders/`, then select **Add**. The launcher can read the version from `version.txt`, the first release heading in `CHANGELOG.md`, or a version-shaped folder name. Enter the version manually if those are unavailable. Each registered build runs from its own folder and uses its own settings and worlds.

### Default Controls
- `W A S D` — Move | `Space` — Jump / Swim Up / Fly Up | `Ctrl` — Sprint / Sprint-Fly (`~2.6×`) | `Shift` — Sneak / Dive / Fly Down | `F` — Toggle Fly
- `Left Click` / `Right Click` (hold supported) — Break (instant in Freeplay, 10-stage 3D Voronoi cracks + hit sparks in Story) / Place block | `Q` / `Ctrl+Q` — Drop Item / Stack | `1–9` or Scroll / Trackpad / Precision Touchpad — 9-Slot Hotbar | `E` — Full Inventory
- `T` / `/` — Chat & Commands (`/help`, `/fly`, `/tp`, `/time`, `/volume`, `/mute`)
- `C` / `F5` — Cycle Camera (First Person / 3rd Person Back / 3rd Person Front / Isometric)
- `F3` — Diagnostic HUD & live Quality / Atmosphere / Bloom / Day-Night / Max FPS tuning
- `F2` — Save PNG screenshot to `screenshots/` | `F1` — Hide HUD | `F11` — Fullscreen | `Esc` — True Pause / Options / Controls

---

## Changelog

- **Release News** in the launcher includes the version history from `CHANGELOG.md` at build time and works offline.
- Full interactive web changelog (zero external dependencies): [`docs/changelog.html`](docs/changelog.html)
- Markdown version history: [`CHANGELOG.md`](CHANGELOG.md)
