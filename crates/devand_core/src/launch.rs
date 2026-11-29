/// Structured launch arguments passed from `tessera-launcher` to `tessera-client`.
#[derive(Debug, Clone, Default)]
pub struct LaunchOptions {
    pub world_id: Option<String>,
    pub skip_menu: bool,
    pub skip_intro: bool,
    pub debug_hud: Option<bool>,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub fullscreen: Option<bool>,
    pub vsync: Option<bool>,
    pub max_fps: Option<u32>, // 0 = Unlimited
    pub render_distance: Option<u32>,
    pub capture_path: Option<String>,
    pub spawn_override: Option<[f32; 5]>, // x, y, z, yaw_deg, pitch_deg
    pub sun_elev_override: Option<f32>,
    pub camera_mode_override: Option<u32>, // 0=FP, 1=TPBack, 2=TPFront, 3=Iso
    pub hold_slot_override: Option<usize>,
    pub capture_frames: Option<u32>,
    pub spawn_demo_drops: bool,
}

impl LaunchOptions {
    pub fn from_env() -> Self {
        let args: Vec<String> = std::env::args().skip(1).collect();
        Self::parse(&args)
    }

    pub fn parse(args: &[String]) -> Self {
        let mut opts = Self::default();
        let mut i = 0;
        while i < args.len() {
            match args[i].as_str() {
                "--world" if i + 1 < args.len() => {
                    opts.world_id = Some(args[i + 1].clone());
                    i += 2;
                }
                "--skip-menu" => {
                    opts.skip_menu = true;
                    i += 1;
                }
                "--skip-intro" => {
                    opts.skip_intro = true;
                    i += 1;
                }
                "--debug-hud" => {
                    opts.debug_hud = Some(true);
                    i += 1;
                }
                "--width" if i + 1 < args.len() => {
                    opts.width = args[i + 1].parse().ok();
                    i += 2;
                }
                "--height" if i + 1 < args.len() => {
                    opts.height = args[i + 1].parse().ok();
                    i += 2;
                }
                "--fullscreen" if i + 1 < args.len() => {
                    opts.fullscreen = args[i + 1].parse().ok();
                    i += 2;
                }
                "--vsync" if i + 1 < args.len() => {
                    opts.vsync = args[i + 1].parse().ok();
                    i += 2;
                }
                "--max-fps" if i + 1 < args.len() => {
                    opts.max_fps = args[i + 1].parse().ok();
                    i += 2;
                }
                "--render-distance" if i + 1 < args.len() => {
                    opts.render_distance = args[i + 1].parse().ok();
                    i += 2;
                }
                "--capture" if i + 1 < args.len() => {
                    opts.capture_path = Some(args[i + 1].clone());
                    i += 2;
                }
                "--spawn" if i + 5 < args.len() => {
                    if let (Ok(x), Ok(y), Ok(z), Ok(yaw), Ok(pitch)) = (
                        args[i + 1].parse(),
                        args[i + 2].parse(),
                        args[i + 3].parse(),
                        args[i + 4].parse(),
                        args[i + 5].parse(),
                    ) {
                        opts.spawn_override = Some([x, y, z, yaw, pitch]);
                    }
                    i += 6;
                }
                "--sun-elev" if i + 1 < args.len() => {
                    opts.sun_elev_override = args[i + 1].parse().ok();
                    i += 2;
                }
                "--camera" if i + 1 < args.len() => {
                    opts.camera_mode_override = args[i + 1].parse().ok();
                    i += 2;
                }
                "--slot" if i + 1 < args.len() => {
                    opts.hold_slot_override = args[i + 1].parse().ok();
                    i += 2;
                }
                "--capture-frames" if i + 1 < args.len() => {
                    opts.capture_frames = args[i + 1].parse().ok();
                    i += 2;
                }
                "--spawn-demo-drops" => {
                    opts.spawn_demo_drops = true;
                    i += 1;
                }
                _ => {
                    i += 1;
                }
            }
        }
        opts
    }

    pub fn to_args(&self) -> Vec<String> {
        let mut out = Vec::new();
        if let Some(id) = &self.world_id {
            out.push("--world".to_string());
            out.push(id.clone());
        }
        if self.skip_menu {
            out.push("--skip-menu".to_string());
        }
        if self.skip_intro {
            out.push("--skip-intro".to_string());
        }
        if self.debug_hud == Some(true) {
            out.push("--debug-hud".to_string());
        }
        if let Some(w) = self.width {
            out.push("--width".to_string());
            out.push(w.to_string());
        }
        if let Some(h) = self.height {
            out.push("--height".to_string());
            out.push(h.to_string());
        }
        if let Some(fs) = self.fullscreen {
            out.push("--fullscreen".to_string());
            out.push(fs.to_string());
        }
        if let Some(vs) = self.vsync {
            out.push("--vsync".to_string());
            out.push(vs.to_string());
        }
        if let Some(fps) = self.max_fps {
            out.push("--max-fps".to_string());
            out.push(fps.to_string());
        }
        if let Some(rd) = self.render_distance {
            out.push("--render-distance".to_string());
            out.push(rd.to_string());
        }
        if let Some(cf) = self.capture_frames {
            out.push("--capture-frames".to_string());
            out.push(cf.to_string());
        }
        if self.spawn_demo_drops {
            out.push("--spawn-demo-drops".to_string());
        }
        out
    }
}
