use std::collections::VecDeque;

/// Fixed-timestep accumulator (60 Hz default) with render interpolation alpha.
#[derive(Debug, Clone)]
pub struct FixedTimestep {
    step_secs: f64,
    accumulator: f64,
    max_frame_dt: f64,
    pub tick_count: u64,
}

impl FixedTimestep {
    pub fn new(hz: f64) -> Self {
        Self {
            step_secs: 1.0 / hz,
            accumulator: 0.0,
            max_frame_dt: 0.1,
            tick_count: 0,
        }
    }

    pub fn step_dt(&self) -> f32 {
        self.step_secs as f32
    }

    /// Returns the current render interpolation factor in `[0.0, 1.0]` without side effects.
    #[inline]
    pub fn alpha(&self) -> f32 {
        (self.accumulator / self.step_secs).clamp(0.0, 1.0) as f32
    }

    pub fn advance<F: FnMut(f32)>(&mut self, frame_dt: f64, mut step_fn: F) -> f32 {
        let clamped = frame_dt.clamp(0.0, self.max_frame_dt);
        self.accumulator += clamped;
        let dt = self.step_secs as f32;
        while self.accumulator >= self.step_secs {
            step_fn(dt);
            self.accumulator -= self.step_secs;
            self.tick_count += 1;
        }
        self.alpha()
    }

    pub fn reset(&mut self) {
        self.accumulator = 0.0;
    }
}

/// Rolling telemetry counters rendered in the full F3 Minecraft + Voxium diagnostic screen.
#[derive(Debug, Clone)]
pub struct FrameMetrics {
    frame_times_ms: VecDeque<f32>,
    pub fps: f32,
    pub fps_1_percent_low: f32,
    pub frame_ms: f32,
    pub min_frame_ms: f32,
    pub peak_frame_ms: f32,
    pub sim_ms: f32,
    pub render_cpu_ms: f32,
    pub gpu_ms: f32,
    pub loaded_chunks: usize,
    pub visible_chunks: usize,
    pub rendered_triangles: usize,
    pub draw_calls: usize,
    pub active_lights: usize,
    pub gpu_name: String,
    pub vulkan_version: String,
    pub present_mode: String,
    pub swapchain_extent: [u32; 2],
}

impl Default for FrameMetrics {
    fn default() -> Self {
        Self {
            frame_times_ms: VecDeque::with_capacity(120),
            fps: 0.0,
            fps_1_percent_low: 0.0,
            frame_ms: 0.0,
            min_frame_ms: 0.0,
            peak_frame_ms: 0.0,
            sim_ms: 0.0,
            render_cpu_ms: 0.0,
            gpu_ms: 0.0,
            loaded_chunks: 0,
            visible_chunks: 0,
            rendered_triangles: 0,
            draw_calls: 0,
            active_lights: 0,
            gpu_name: "Unknown GPU".to_string(),
            vulkan_version: "Vulkan 1.3".to_string(),
            present_mode: "IMMEDIATE".to_string(),
            swapchain_extent: [1600, 900],
        }
    }
}

impl FrameMetrics {
    pub fn record_frame(&mut self, dt_secs: f32) {
        let ms = (dt_secs * 1000.0).clamp(0.01, 500.0);
        if self.frame_times_ms.len() >= 120 {
            self.frame_times_ms.pop_front();
        }
        self.frame_times_ms.push_back(ms);

        let len = self.frame_times_ms.len().max(1);
        let sum: f32 = self.frame_times_ms.iter().sum();
        let avg = (sum / len as f32).max(0.001);
        self.frame_ms = avg;
        self.fps = 1000.0 / avg;

        self.min_frame_ms = self
            .frame_times_ms
            .iter()
            .copied()
            .fold(f32::INFINITY, f32::min);
        self.peak_frame_ms = self
            .frame_times_ms
            .iter()
            .copied()
            .fold(0.0f32, f32::max);

        // Compute 1% Low FPS (99th percentile worst frame time in rolling window)
        let mut sorted: Vec<f32> = self.frame_times_ms.iter().copied().collect();
        sorted.sort_by(|a, b| a.total_cmp(b));
        let p99_idx = ((sorted.len() as f32) * 0.99).floor() as usize;
        let p99_ms = sorted[p99_idx.min(sorted.len() - 1)].max(0.001);
        self.fps_1_percent_low = 1000.0 / p99_ms;
    }

    pub fn frame_history(&self) -> &VecDeque<f32> {
        &self.frame_times_ms
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fixed_timestep_alpha_is_pure_and_matches_advance() {
        let mut ts = FixedTimestep::new(60.0);
        assert_eq!(ts.alpha(), 0.0);

        let mut ticks = 0u32;
        let a = ts.advance(0.025, |_| ticks += 1);
        assert_eq!(ticks, 1);
        assert!((a - 0.5).abs() < 1e-4, "Expected alpha ~0.5, got {a}");

        // Calling alpha() repeatedly has zero side effects and returns bit-identical values.
        for _ in 0..100 {
            assert_eq!(ts.alpha().to_bits(), a.to_bits());
        }
        assert_eq!(ts.tick_count, 1);

        ts.reset();
        assert_eq!(ts.alpha(), 0.0);
    }
}
