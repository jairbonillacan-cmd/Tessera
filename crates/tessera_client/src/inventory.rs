use crate::brand::colors;
use devand_voxel::{BlockId, ItemCategory, ALL_INVENTORY_ITEMS, DEFAULT_HOTBAR_9};

/// Number of active slots on the player's hotbar (keys `1`–`9` + mouse wheel).
pub const HOTBAR_SIZE: usize = 9;

/// Inventory filter categories matching Tessera's block & item taxonomy.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InventoryCategory {
    All,
    Terrain,
    Building,
    Nature,
    Lighting,
    Sculpted,
}

impl InventoryCategory {
    pub const ALL: &'static [Self] = &[
        Self::All,
        Self::Terrain,
        Self::Building,
        Self::Nature,
        Self::Lighting,
        Self::Sculpted,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::All => "All",
            Self::Terrain => "Terrain",
            Self::Building => "Building",
            Self::Nature => "Nature",
            Self::Lighting => "Lighting",
            Self::Sculpted => "Sculpted",
        }
    }
}

/// Action emitted by the Inventory overlay for the client to apply.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InventoryAction {
    Close,
    SelectSlot(usize),
    Equipped { slot: usize, block: BlockId },
}

/// Default 9-slot hotbar layout spanning terrain, building, lighting, and sculpted architecture.
/// Preserves slot `4` = `BlockId::AMBER_LANTERN` for `--slot 4` captures.
pub fn default_hotbar() -> [BlockId; HOTBAR_SIZE] {
    DEFAULT_HOTBAR_9
}

/// Full catalog of blocks, placeable ground flora, and sculpted architectural composite blocks.
pub fn inventory_catalog() -> &'static [BlockId] {
    ALL_INVENTORY_ITEMS
}

/// Primary category for a block/item mapped directly from `devand_voxel::ItemCategory`.
pub fn block_category(block: BlockId) -> InventoryCategory {
    match block.category() {
        ItemCategory::Terrain => InventoryCategory::Terrain,
        ItemCategory::Building => InventoryCategory::Building,
        ItemCategory::Nature => InventoryCategory::Nature,
        ItemCategory::Lighting => InventoryCategory::Lighting,
        ItemCategory::MicroVoxels => InventoryCategory::Sculpted,
    }
}

/// Returns `true` if `block` belongs in `category` (including cross-tag support for sculpted composites & lighting).
pub fn block_matches_category(block: BlockId, category: InventoryCategory) -> bool {
    match category {
        InventoryCategory::All => true,
        InventoryCategory::Sculpted => block.is_composite() || block.def().subvoxel,
        InventoryCategory::Lighting => block.def().light_radius > 0.0,
        other => block_category(block) == other,
    }
}

/// Concise atmospheric tooltip description for each catalog block/item.
pub fn block_description(block: BlockId) -> &'static str {
    let def = block.def();
    match block {
        BlockId::GRASS => "Lush woodland turf crowned with sunlit meadow grass.",
        BlockId::DIRT => "Rich dark forest loam dug from beneath the surface.",
        BlockId::FOREST_PATH => "Trodden woodland trail dusted with fallen golden leaves.",
        BlockId::STONE => "Dense carved stone masonry for walls, steps, and plinths.",
        BlockId::MOSSY_STONE => "Weathered ruin ashlar softened with emerald woodland moss.",
        BlockId::WOOD => "Sturdy timber log with natural bark grain and heartwood rings.",
        BlockId::AMBER_LANTERN => {
            "Warm HDR amber lantern casting 15.5 m real-time point light in hand and world."
        }
        BlockId::BRANCH_CLUSTER => {
            "Sculpted woodland timber branch with layered canopy leaves. Breaks as 1 whole unit."
        }
        BlockId::WATER => "Clear reflective water with animated ripples and aquatic buoyancy.",
        BlockId::GRASS_TUFT => "Swaying woodland meadow tuft — harvest and plant anywhere.",
        BlockId::FERN => "Lush shade-loving forest fern frond with instant zero-lag harvest.",
        BlockId::BLUEBELL => "Vibrant cobalt bluebell blossom cluster brightening forest paths.",
        BlockId::MUSHROOM => "Spotted red woodland mushroom cap thriving near mossy stone and roots.",
        BlockId::CARVED_PILLAR => {
            "Chunky carved stone pillar with stepped plinth and capital. Breaks as 1 whole unit."
        }
        BlockId::LANTERN_POST => {
            "Sculpted stone lantern post casting 14.5 m warm HDR amber light. Breaks as 1 whole unit."
        }
        BlockId::TIMBER_BEAM => {
            "Sturdy oak architectural crossbeam with corner brackets. Breaks as 1 whole unit."
        }
        BlockId::STONE_SLAB => {
            "Solid half-height 0.5 m carved stone slab for smooth steps and ledges. Breaks as 1 whole unit."
        }
        BlockId::MOSSY_PLINTH => {
            "Weathered tiered ruin plinth crowned with emerald moss. Breaks as 1 whole unit."
        }
        _ => {
            if block.is_composite() {
                "Sculpted architectural composite block. Breaks as 1 whole unit."
            } else if def.light_radius > 0.0 {
                "Emissive light-casting block illuminating dark interiors."
            } else if block.is_flora() {
                "Natural woodland flora that can be harvested and placed freely."
            } else {
                "Placeable Tessera voxel block."
            }
        }
    }
}

/// Persistent client inventory & 9-slot hotbar state.
pub struct InventoryState {
    pub open: bool,
    pub category: InventoryCategory,
    pub search: String,
    pub search_focused: bool,
    pub hotbar: [BlockId; HOTBAR_SIZE],
}

impl Default for InventoryState {
    fn default() -> Self {
        Self {
            open: false,
            category: InventoryCategory::All,
            search: String::new(),
            search_focused: false,
            hotbar: default_hotbar(),
        }
    }
}

impl InventoryState {
    pub fn open(&mut self) {
        self.open = true;
        self.search_focused = false;
    }

    pub fn close(&mut self) {
        self.open = false;
        self.search_focused = false;
    }

    #[inline]
    pub fn selected_block(&self, selected_slot: usize) -> BlockId {
        self.hotbar[selected_slot.min(HOTBAR_SIZE - 1)]
    }

    pub fn assign_slot(&mut self, slot: usize, block: BlockId) {
        if slot < HOTBAR_SIZE {
            self.hotbar[slot] = block;
        }
    }

    pub fn filtered_items(&self) -> Vec<BlockId> {
        let query = self.search.trim().to_lowercase();
        inventory_catalog()
            .iter()
            .copied()
            .filter(|&block| {
                if !block_matches_category(block, self.category) {
                    return false;
                }
                if query.is_empty() {
                    return true;
                }
                let def = block.def();
                def.display_name.to_lowercase().contains(&query)
                    || def.key.to_lowercase().contains(&query)
                    || block_category(block)
                        .label()
                        .to_lowercase()
                        .contains(&query)
            })
            .collect()
    }
}

/// Renders a crisp, Tessera v2 vector block/item icon inside `rect`.
/// Shared between the 9-slot gameplay hotbar and Inventory catalog cards.
pub fn draw_block_icon(painter: &egui::Painter, rect: egui::Rect, block: BlockId) {
    let def = block.def();
    let base = egui::Color32::from_rgb(def.hud_rgb[0], def.hud_rgb[1], def.hud_rgb[2]);
    let lighten = |c: egui::Color32, add: u8| {
        egui::Color32::from_rgb(
            c.r().saturating_add(add),
            c.g().saturating_add(add),
            c.b().saturating_add(add),
        )
    };
    let darken = |c: egui::Color32, sub: u8| {
        egui::Color32::from_rgb(
            c.r().saturating_sub(sub),
            c.g().saturating_sub(sub),
            c.b().saturating_sub(sub),
        )
    };

    // Bespoke icons for the 5 bold sculpted architectural composite blocks
    match block {
        BlockId::CARVED_PILLAR => {
            let w = rect.width();
            let h = rect.height();
            let stone_hi = lighten(base, 26);
            let stone_lo = darken(base, 36);
            // Wide capital & plinth base
            let cap = egui::Rect::from_min_max(
                egui::pos2(rect.min.x + w * 0.10, rect.min.y + h * 0.04),
                egui::pos2(rect.max.x - w * 0.10, rect.min.y + h * 0.24),
            );
            let base_plinth = egui::Rect::from_min_max(
                egui::pos2(rect.min.x + w * 0.08, rect.max.y - h * 0.22),
                egui::pos2(rect.max.x - w * 0.08, rect.max.y - h * 0.02),
            );
            let shaft = egui::Rect::from_min_max(
                egui::pos2(rect.min.x + w * 0.24, rect.min.y + h * 0.24),
                egui::pos2(rect.max.x - w * 0.24, rect.max.y - h * 0.22),
            );
            painter.rect_filled(shaft, 1.0, base);
            painter.rect_filled(cap, 1.5, stone_hi);
            painter.rect_filled(base_plinth, 1.5, darken(base, 14));
            // Vertical flute groove lines on column shaft
            for frac in [0.40f32, 0.60] {
                let x = rect.min.x + w * frac;
                painter.line_segment(
                    [
                        egui::pos2(x, shaft.min.y + 1.5),
                        egui::pos2(x, shaft.max.y - 1.5),
                    ],
                    egui::Stroke::new(1.1_f32, stone_lo),
                );
            }
            for part in [cap, shaft, base_plinth] {
                painter.rect_stroke(
                    part,
                    1.0,
                    egui::Stroke::new(1.0_f32, stone_lo),
                    egui::StrokeKind::Inside,
                );
            }
            return;
        }
        BlockId::LANTERN_POST => {
            let w = rect.width();
            let h = rect.height();
            let stone = egui::Color32::from_rgb(122, 130, 136);
            let stone_hi = egui::Color32::from_rgb(154, 162, 168);
            let stone_lo = egui::Color32::from_rgb(68, 74, 78);
            // Stone roof cap, glowing amber chamber, vertical stone post & wide base
            let roof = egui::Rect::from_min_max(
                egui::pos2(rect.min.x + w * 0.08, rect.min.y + h * 0.04),
                egui::pos2(rect.max.x - w * 0.08, rect.min.y + h * 0.22),
            );
            let lantern = egui::Rect::from_min_max(
                egui::pos2(rect.min.x + w * 0.22, rect.min.y + h * 0.22),
                egui::pos2(rect.max.x - w * 0.22, rect.min.y + h * 0.56),
            );
            let post = egui::Rect::from_min_max(
                egui::pos2(rect.min.x + w * 0.34, rect.min.y + h * 0.56),
                egui::pos2(rect.max.x - w * 0.34, rect.max.y - h * 0.18),
            );
            let plinth = egui::Rect::from_min_max(
                egui::pos2(rect.min.x + w * 0.14, rect.max.y - h * 0.18),
                egui::pos2(rect.max.x - w * 0.14, rect.max.y - h * 0.02),
            );
            painter.rect_filled(post, 1.0, stone);
            painter.rect_filled(plinth, 1.5, darken(stone, 14));
            painter.rect_filled(lantern, 1.5, egui::Color32::from_rgb(248, 168, 44));
            painter.rect_filled(
                lantern.shrink2(egui::vec2(w * 0.09, h * 0.06)),
                1.0,
                egui::Color32::from_rgb(255, 244, 190),
            );
            painter.rect_filled(roof, 1.5, stone_hi);
            for part in [roof, lantern, post, plinth] {
                painter.rect_stroke(
                    part,
                    1.0,
                    egui::Stroke::new(1.0_f32, stone_lo),
                    egui::StrokeKind::Inside,
                );
            }
            return;
        }
        BlockId::TIMBER_BEAM => {
            let w = rect.width();
            let h = rect.height();
            let wood_hi = lighten(base, 28);
            let wood_lo = darken(base, 36);
            // Sturdy horizontal top crossbeam + dual corner corbel brackets
            let beam = egui::Rect::from_min_max(
                egui::pos2(rect.min.x + w * 0.04, rect.min.y + h * 0.14),
                egui::pos2(rect.max.x - w * 0.04, rect.min.y + h * 0.48),
            );
            let left_br = egui::Rect::from_min_max(
                egui::pos2(rect.min.x + w * 0.08, rect.min.y + h * 0.48),
                egui::pos2(rect.min.x + w * 0.34, rect.max.y - h * 0.14),
            );
            let right_br = egui::Rect::from_min_max(
                egui::pos2(rect.max.x - w * 0.34, rect.min.y + h * 0.48),
                egui::pos2(rect.max.x - w * 0.08, rect.max.y - h * 0.14),
            );
            painter.rect_filled(left_br, 1.0, darken(base, 14));
            painter.rect_filled(right_br, 1.0, darken(base, 14));
            painter.rect_filled(beam, 1.5, base);
            painter.rect_filled(
                egui::Rect::from_min_max(
                    beam.min,
                    egui::pos2(beam.max.x, beam.min.y + beam.height() * 0.34),
                ),
                1.0,
                wood_hi,
            );
            for part in [beam, left_br, right_br] {
                painter.rect_stroke(
                    part,
                    1.0,
                    egui::Stroke::new(1.0_f32, wood_lo),
                    egui::StrokeKind::Inside,
                );
            }
            return;
        }
        BlockId::STONE_SLAB => {
            let w = rect.width();
            let h = rect.height();
            let slab = egui::Rect::from_min_max(
                egui::pos2(rect.min.x + w * 0.04, rect.center().y),
                egui::pos2(rect.max.x - w * 0.04, rect.max.y - h * 0.04),
            );
            painter.rect_filled(slab, 2.0, base);
            painter.rect_filled(
                egui::Rect::from_min_max(
                    slab.min,
                    egui::pos2(slab.max.x, slab.min.y + slab.height() * 0.32),
                ),
                1.5,
                lighten(base, 28),
            );
            painter.line_segment(
                [
                    egui::pos2(slab.center().x, slab.min.y + slab.height() * 0.34),
                    egui::pos2(slab.center().x, slab.max.y - 1.0),
                ],
                egui::Stroke::new(1.1_f32, darken(base, 36)),
            );
            painter.rect_stroke(
                slab,
                2.0,
                egui::Stroke::new(1.0_f32, darken(base, 44)),
                egui::StrokeKind::Inside,
            );
            return;
        }
        BlockId::MOSSY_PLINTH => {
            let w = rect.width();
            let h = rect.height();
            let stone = egui::Color32::from_rgb(112, 120, 122);
            let moss = egui::Color32::from_rgb(76, 134, 68);
            let stone_lo = darken(stone, 42);
            let lower = egui::Rect::from_min_max(
                egui::pos2(rect.min.x + w * 0.04, rect.center().y + h * 0.02),
                egui::pos2(rect.max.x - w * 0.04, rect.max.y - h * 0.04),
            );
            let upper = egui::Rect::from_min_max(
                egui::pos2(rect.min.x + w * 0.16, rect.min.y + h * 0.18),
                egui::pos2(rect.max.x - w * 0.16, rect.center().y + h * 0.04),
            );
            let moss_cap = egui::Rect::from_min_max(
                upper.min,
                egui::pos2(upper.max.x, upper.min.y + upper.height() * 0.42),
            );
            painter.rect_filled(lower, 1.5, darken(stone, 12));
            painter.rect_filled(upper, 1.5, stone);
            painter.rect_filled(moss_cap, 1.5, moss);
            for part in [lower, upper] {
                painter.rect_stroke(
                    part,
                    1.5,
                    egui::Stroke::new(1.0_f32, stone_lo),
                    egui::StrokeKind::Inside,
                );
            }
            return;
        }
        _ => {}
    }

    if block == BlockId::AMBER_LANTERN || def.light_radius > 0.0 {
        // Sculpted 3D-inspired lantern silhouette with iron frame & glowing HDR amber core
        let w = rect.width();
        let h = rect.height();
        let cx = rect.center().x;
        let iron = egui::Color32::from_rgb(44, 48, 50);
        let iron_hi = egui::Color32::from_rgb(76, 82, 84);
        // Hanging ring
        painter.circle_stroke(
            egui::pos2(cx, rect.min.y + h * 0.12),
            w * 0.11,
            egui::Stroke::new(1.5_f32, iron_hi),
        );
        // Top cap & base
        painter.rect_filled(
            egui::Rect::from_min_max(
                egui::pos2(rect.min.x + w * 0.16, rect.min.y + h * 0.19),
                egui::pos2(rect.max.x - w * 0.16, rect.min.y + h * 0.31),
            ),
            1.5,
            iron_hi,
        );
        painter.rect_filled(
            egui::Rect::from_min_max(
                egui::pos2(rect.min.x + w * 0.14, rect.max.y - h * 0.16),
                egui::pos2(rect.max.x - w * 0.14, rect.max.y),
            ),
            1.5,
            iron,
        );
        // Glowing amber glass body
        let body = egui::Rect::from_min_max(
            egui::pos2(rect.min.x + w * 0.20, rect.min.y + h * 0.31),
            egui::pos2(rect.max.x - w * 0.20, rect.max.y - h * 0.16),
        );
        painter.rect_filled(body, 2.0, base);
        painter.rect_filled(
            body.shrink2(egui::vec2(w * 0.11, h * 0.09)),
            1.5,
            egui::Color32::from_rgb(255, 242, 184),
        );
        // Iron side struts
        painter.rect_stroke(
            body,
            2.0,
            egui::Stroke::new(1.5_f32, iron),
            egui::StrokeKind::Inside,
        );
        return;
    }

    if block.is_water() {
        // Translucent shimmering water cube with wave crests
        painter.rect_filled(rect, 2.5, egui::Color32::from_rgb(30, 112, 152));
        let top_band = egui::Rect::from_min_max(
            rect.min,
            egui::pos2(rect.max.x, rect.min.y + rect.height() * 0.32),
        );
        painter.rect_filled(top_band, 2.0, egui::Color32::from_rgb(76, 178, 208));
        let w = rect.width();
        let h = rect.height();
        let ripple_col = egui::Color32::from_rgba_unmultiplied(215, 248, 255, 190);
        painter.line_segment(
            [
                egui::pos2(rect.min.x + w * 0.16, rect.min.y + h * 0.48),
                egui::pos2(rect.min.x + w * 0.56, rect.min.y + h * 0.48),
            ],
            egui::Stroke::new(1.6_f32, ripple_col),
        );
        painter.line_segment(
            [
                egui::pos2(rect.min.x + w * 0.38, rect.min.y + h * 0.70),
                egui::pos2(rect.min.x + w * 0.84, rect.min.y + h * 0.70),
            ],
            egui::Stroke::new(1.6_f32, ripple_col),
        );
        painter.rect_stroke(
            rect,
            2.5,
            egui::Stroke::new(1.0_f32, egui::Color32::from_rgb(122, 214, 232)),
            egui::StrokeKind::Inside,
        );
        return;
    }

    if block == BlockId::BRANCH_CLUSTER || def.subvoxel {
        // Sculpted sub-voxel timber branch + emerald & autumn leaves
        let w = rect.width();
        let h = rect.height();
        let bark = egui::Color32::from_rgb(120, 82, 48);
        let stem = egui::Rect::from_min_max(
            egui::pos2(rect.center().x - w * 0.11, rect.center().y - h * 0.08),
            egui::pos2(rect.center().x + w * 0.11, rect.max.y),
        );
        painter.rect_filled(stem, 1.0, bark);
        let leaf_main = egui::Rect::from_min_max(
            egui::pos2(rect.min.x + w * 0.10, rect.min.y + h * 0.10),
            egui::pos2(rect.max.x - w * 0.10, rect.center().y + h * 0.14),
        );
        painter.rect_filled(leaf_main, 3.0, base);
        let leaf_hi = egui::Rect::from_min_max(
            egui::pos2(rect.min.x + w * 0.22, rect.min.y + h * 0.02),
            egui::pos2(rect.max.x - w * 0.24, rect.min.y + h * 0.36),
        );
        painter.rect_filled(leaf_hi, 2.5, lighten(base, 26));
        let autumn_dot = egui::Rect::from_min_max(
            egui::pos2(rect.max.x - w * 0.34, rect.min.y + h * 0.28),
            egui::pos2(rect.max.x - w * 0.14, rect.min.y + h * 0.48),
        );
        painter.rect_filled(autumn_dot, 1.5, egui::Color32::from_rgb(198, 138, 56));
        return;
    }

    if def.key.contains("mushroom") {
        let w = rect.width();
        let h = rect.height();
        let stalk = egui::Rect::from_min_max(
            egui::pos2(rect.center().x - w * 0.13, rect.center().y),
            egui::pos2(rect.center().x + w * 0.13, rect.max.y - h * 0.04),
        );
        painter.rect_filled(stalk, 1.5, colors::HUESO);
        let cap = egui::Rect::from_min_max(
            egui::pos2(rect.min.x + w * 0.12, rect.min.y + h * 0.16),
            egui::pos2(rect.max.x - w * 0.12, rect.center().y + h * 0.08),
        );
        painter.rect_filled(cap, 6.0, base);
        painter.circle_filled(
            egui::pos2(rect.center().x - w * 0.14, rect.min.y + h * 0.34),
            w * 0.07,
            colors::HUESO,
        );
        painter.circle_filled(
            egui::pos2(rect.center().x + w * 0.15, rect.min.y + h * 0.38),
            w * 0.06,
            colors::HUESO,
        );
        return;
    }

    if def.key.contains("bluebell") || def.key.contains("fern") || def.key.contains("tuft") {
        let w = rect.width();
        let h = rect.height();
        let stem_col = egui::Color32::from_rgb(66, 136, 68);
        for dx in [-0.20f32, 0.0, 0.20] {
            painter.line_segment(
                [
                    egui::pos2(rect.center().x, rect.max.y - h * 0.06),
                    egui::pos2(rect.center().x + w * dx * 1.4, rect.min.y + h * 0.22),
                ],
                egui::Stroke::new(2.2_f32, stem_col),
            );
        }
        if def.key.contains("bluebell") {
            painter.circle_filled(
                egui::pos2(rect.center().x + w * 0.18, rect.min.y + h * 0.26),
                w * 0.13,
                base,
            );
            painter.circle_filled(
                egui::pos2(rect.center().x - w * 0.18, rect.min.y + h * 0.34),
                w * 0.11,
                lighten(base, 24),
            );
        }
        return;
    }

    // Standard full voxel block with crafted face detail
    match block {
        BlockId::GRASS => {
            let dirt = egui::Color32::from_rgb(112, 78, 52);
            painter.rect_filled(rect, 2.0, dirt);
            let turf = egui::Rect::from_min_max(
                rect.min,
                egui::pos2(rect.max.x, rect.min.y + rect.height() * 0.38),
            );
            painter.rect_filled(turf, 2.0, base);
            let hi = egui::Rect::from_min_max(
                rect.min,
                egui::pos2(rect.max.x, rect.min.y + rect.height() * 0.16),
            );
            painter.rect_filled(hi, 1.5, lighten(base, 26));
        }
        BlockId::FOREST_PATH => {
            let dirt = egui::Color32::from_rgb(104, 72, 48);
            painter.rect_filled(rect, 2.0, dirt);
            let cap = egui::Rect::from_min_max(
                rect.min,
                egui::pos2(rect.max.x, rect.min.y + rect.height() * 0.42),
            );
            painter.rect_filled(cap, 2.0, base);
            let fleck = egui::Rect::from_min_size(
                rect.min + egui::vec2(rect.width() * 0.22, rect.height() * 0.12),
                egui::vec2(rect.width() * 0.18, rect.height() * 0.14),
            );
            painter.rect_filled(fleck, 1.0, egui::Color32::from_rgb(208, 152, 66));
        }
        BlockId::WOOD => {
            painter.rect_filled(rect, 2.0, base);
            let top = egui::Rect::from_min_max(
                rect.min,
                egui::pos2(rect.max.x, rect.min.y + rect.height() * 0.24),
            );
            painter.rect_filled(top, 1.5, lighten(base, 36));
            let grain = darken(base, 28);
            for frac in [0.28f32, 0.56, 0.78] {
                let x = rect.min.x + rect.width() * frac;
                painter.line_segment(
                    [
                        egui::pos2(x, rect.min.y + rect.height() * 0.26),
                        egui::pos2(x, rect.max.y - 2.0),
                    ],
                    egui::Stroke::new(1.2_f32, grain),
                );
            }
        }
        BlockId::MOSSY_STONE => {
            let stone = egui::Color32::from_rgb(112, 120, 124);
            painter.rect_filled(rect, 2.0, stone);
            let moss = egui::Color32::from_rgb(76, 130, 68);
            painter.rect_filled(
                egui::Rect::from_min_max(
                    rect.min,
                    egui::pos2(rect.min.x + rect.width() * 0.65, rect.min.y + rect.height() * 0.34),
                ),
                1.5,
                moss,
            );
            painter.rect_filled(
                egui::Rect::from_min_max(
                    egui::pos2(rect.min.x + rect.width() * 0.45, rect.max.y - rect.height() * 0.36),
                    rect.max,
                ),
                1.5,
                darken(moss, 14),
            );
        }
        _ => {
            painter.rect_filled(rect, 2.0, base);
            let top = egui::Rect::from_min_max(
                rect.min,
                egui::pos2(rect.max.x, rect.min.y + rect.height() * 0.24),
            );
            painter.rect_filled(top, 1.5, lighten(base, 24));
            let bot = egui::Rect::from_min_max(
                egui::pos2(rect.min.x, rect.max.y - rect.height() * 0.20),
                rect.max,
            );
            painter.rect_filled(bot, 1.0, darken(base, 22));
        }
    }

    painter.rect_stroke(
        rect,
        2.0,
        egui::Stroke::new(1.0_f32, darken(base, 44)),
        egui::StrokeKind::Inside,
    );
}

/// Renders the full Tessera v2 Inventory modal (`E` / `I`).
/// Only called during `ScreenState::Playing` when `inventory.open` is true.
pub fn draw_inventory_overlay(
    ctx: &egui::Context,
    inventory: &mut InventoryState,
    selected_slot: usize,
) -> Vec<InventoryAction> {
    let mut actions = Vec::new();
    let active_slot = selected_slot.min(HOTBAR_SIZE - 1);

    // Subtle Basalto backdrop scrim
    let bg_painter = ctx.layer_painter(egui::LayerId::new(
        egui::Order::Middle,
        egui::Id::new("inventory_scrim"),
    ));
    bg_painter.rect_filled(
        ctx.screen_rect(),
        0.0,
        egui::Color32::from_rgba_unmultiplied(
            colors::BASALTO_DEEP.r(),
            colors::BASALTO_DEEP.g(),
            colors::BASALTO_DEEP.b(),
            174,
        ),
    );

    // Detect digit keys 1..=9 for instant hover-assign (only when search field is NOT focused!)
    let pressed_hotbar_digit: Option<usize> = if !inventory.search_focused {
        ctx.input(|i| {
            let keys = [
                egui::Key::Num1,
                egui::Key::Num2,
                egui::Key::Num3,
                egui::Key::Num4,
                egui::Key::Num5,
                egui::Key::Num6,
                egui::Key::Num7,
                egui::Key::Num8,
                egui::Key::Num9,
            ];
            keys.iter().position(|&k| i.key_pressed(k))
        })
    } else {
        None
    };

    let filtered = inventory.filtered_items();

    egui::Area::new(egui::Id::new("tessera_inventory_modal"))
        .order(egui::Order::Foreground)
        .movable(false)
        .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
        .show(ctx, |ui| {
            let modal_w = (ctx.screen_rect().width() - 80.0).clamp(560.0, 740.0);
            egui::Frame::NONE
                .fill(egui::Color32::from_rgba_unmultiplied(
                    colors::BASALTO.r(),
                    colors::BASALTO.g(),
                    colors::BASALTO.b(),
                    248,
                ))
                .stroke(egui::Stroke::new(1.5_f32, colors::PIZARRA_LIGHT))
                .corner_radius(6.0)
                .inner_margin(18.0)
                .show(ui, |ui| {
                    ui.set_width(modal_w);

                    // 1. Header Row
                    ui.horizontal(|ui| {
                        ui.vertical(|ui| {
                            ui.label(
                                egui::RichText::new("INVENTORY")
                                    .size(20.0)
                                    .strong()
                                    .color(colors::HUESO),
                            );
                            ui.label(
                                egui::RichText::new(
                                    "CLICK ITEM TO EQUIP  ·  HOVER + PRESS 1–9 TO ASSIGN SLOT",
                                )
                                .size(10.5)
                                .monospace()
                                .color(colors::BRONCE),
                            );
                        });
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            let close_btn = egui::Button::new(
                                egui::RichText::new("✕  Close [E / ESC]")
                                    .size(12.0)
                                    .monospace()
                                    .color(colors::HUESO),
                            )
                            .fill(colors::PIZARRA)
                            .stroke(egui::Stroke::new(1.0_f32, colors::PIZARRA_LIGHT))
                            .corner_radius(4.0);
                            if ui.add(close_btn).clicked() {
                                actions.push(InventoryAction::Close);
                            }
                        });
                    });

                    ui.add_space(10.0);

                    // 2. Category Tabs & Live Search Input
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = egui::vec2(6.0, 6.0);
                        for &cat in InventoryCategory::ALL {
                            let active = inventory.category == cat;
                            let btn = egui::Button::new(
                                egui::RichText::new(cat.label())
                                    .size(12.0)
                                    .strong()
                                    .color(if active { colors::BASALTO } else { colors::HUESO }),
                            )
                            .fill(if active { colors::PATINA } else { colors::PIZARRA })
                            .stroke(egui::Stroke::new(
                                1.0_f32,
                                if active {
                                    colors::PATINA
                                } else {
                                    colors::PIZARRA_LIGHT
                                },
                            ))
                            .corner_radius(4.0);
                            if ui.add(btn).clicked() {
                                inventory.category = cat;
                            }
                        }
                    });

                    ui.add_space(8.0);
                    egui::Frame::NONE
                        .fill(colors::BASALTO_DEEP)
                        .stroke(egui::Stroke::new(
                            1.0_f32,
                            if inventory.search_focused {
                                colors::PATINA
                            } else {
                                colors::PIZARRA_LIGHT
                            },
                        ))
                        .corner_radius(4.0)
                        .inner_margin(egui::Margin::symmetric(10, 6))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.label(
                                    egui::RichText::new("SEARCH")
                                        .size(10.5)
                                        .monospace()
                                        .color(colors::BRONCE),
                                );
                                ui.add_space(6.0);
                                let edit = egui::TextEdit::singleline(&mut inventory.search)
                                    .desired_width(modal_w - 140.0)
                                    .font(egui::TextStyle::Monospace)
                                    .text_color(colors::HUESO)
                                    .frame(false)
                                    .hint_text("Filter blocks, flora, lanterns, sculpted architecture...");
                                let resp = ui.add(edit);
                                inventory.search_focused = resp.has_focus();
                                if !inventory.search.is_empty() {
                                    if ui
                                        .add(
                                            egui::Button::new(
                                                egui::RichText::new("✕")
                                                    .size(11.5)
                                                    .color(colors::HUESO_MUTED),
                                            )
                                            .fill(colors::PIZARRA)
                                            .corner_radius(3.0),
                                        )
                                        .clicked()
                                    {
                                        inventory.search.clear();
                                    }
                                }
                            });
                        });

                    ui.add_space(12.0);

                    // 3. Item Catalog Grid
                    let grid_h = 274.0;
                    egui::Frame::NONE
                        .fill(egui::Color32::from_rgba_unmultiplied(
                            colors::BASALTO_DEEP.r(),
                            colors::BASALTO_DEEP.g(),
                            colors::BASALTO_DEEP.b(),
                            220,
                        ))
                        .stroke(egui::Stroke::new(1.0_f32, colors::PIZARRA))
                        .corner_radius(4.0)
                        .inner_margin(10.0)
                        .show(ui, |ui| {
                            ui.set_min_height(grid_h);
                            if filtered.is_empty() {
                                ui.vertical_centered(|ui| {
                                    ui.add_space(86.0);
                                    ui.label(
                                        egui::RichText::new("No blocks match your current filter.")
                                            .size(13.5)
                                            .color(colors::HUESO_MUTED),
                                    );
                                    ui.add_space(8.0);
                                    if ui
                                        .add(
                                            egui::Button::new(
                                                egui::RichText::new("Reset Filter")
                                                    .color(colors::BASALTO)
                                                    .strong(),
                                            )
                                            .fill(colors::PATINA)
                                            .corner_radius(4.0),
                                        )
                                        .clicked()
                                    {
                                        inventory.category = InventoryCategory::All;
                                        inventory.search.clear();
                                    }
                                });
                            } else {
                                let cols = ((modal_w - 40.0) / 132.0).floor().max(4.0) as usize;
                                let card_w = ((modal_w - 28.0) - (cols as f32 - 1.0) * 8.0)
                                    / cols as f32;
                                let card_h = 104.0;

                                egui::ScrollArea::vertical()
                                    .max_height(grid_h)
                                    .show(ui, |ui| {
                                        for row in filtered.chunks(cols) {
                                            ui.horizontal(|ui| {
                                                ui.spacing_mut().item_spacing.x = 8.0;
                                                for &block in row {
                                                    let equipped_slot = inventory
                                                        .hotbar
                                                        .iter()
                                                        .position(|&b| b == block);
                                                    let is_active_block =
                                                        inventory.hotbar[active_slot] == block;
                                                    let (rect, resp) = ui.allocate_exact_size(
                                                        egui::vec2(card_w, card_h),
                                                        egui::Sense::click(),
                                                    );
                                                    let hovered = resp.hovered();
                                                    let p = ui.painter();

                                                    let fill = if hovered {
                                                        colors::PIZARRA_LIGHT
                                                    } else if is_active_block {
                                                        colors::PIZARRA
                                                    } else {
                                                        colors::BASALTO
                                                    };
                                                    let stroke_col = if hovered || is_active_block {
                                                        colors::PATINA
                                                    } else {
                                                        colors::PIZARRA
                                                    };
                                                    p.rect_filled(rect, 4.0, fill);
                                                    p.rect_stroke(
                                                        rect,
                                                        4.0,
                                                        egui::Stroke::new(
                                                            if hovered || is_active_block {
                                                                1.5_f32
                                                            } else {
                                                                1.0_f32
                                                            },
                                                            stroke_col,
                                                        ),
                                                        egui::StrokeKind::Inside,
                                                    );

                                                    // Top-left hotbar badge if already equipped
                                                    if let Some(slot_idx) = equipped_slot {
                                                        let badge = egui::Rect::from_min_size(
                                                            rect.min + egui::vec2(6.0, 5.0),
                                                            egui::vec2(22.0, 15.0),
                                                        );
                                                        p.rect_filled(badge, 2.5, colors::PATINA);
                                                        p.text(
                                                            badge.center(),
                                                            egui::Align2::CENTER_CENTER,
                                                            format!("#{}", slot_idx + 1),
                                                            egui::FontId::monospace(9.5),
                                                            colors::BASALTO,
                                                        );
                                                    }

                                                    // Top-right special property tag
                                                    let def = block.def();
                                                    let badge_tag = if def.light_radius > 0.0 {
                                                        Some("LIGHT")
                                                    } else if block.is_composite() {
                                                        Some("SCULPT")
                                                    } else if def.subvoxel {
                                                        Some("SUB")
                                                    } else {
                                                        None
                                                    };
                                                    if let Some(tag) = badge_tag {
                                                        p.text(
                                                            egui::pos2(
                                                                rect.max.x - 6.0,
                                                                rect.min.y + 6.0,
                                                            ),
                                                            egui::Align2::RIGHT_TOP,
                                                            tag,
                                                            egui::FontId::monospace(9.0),
                                                            colors::BRONCE,
                                                        );
                                                    }

                                                    // Block visual icon
                                                    let icon_rect = egui::Rect::from_center_size(
                                                        egui::pos2(
                                                            rect.center().x,
                                                            rect.min.y + 42.0,
                                                        ),
                                                        egui::vec2(38.0, 38.0),
                                                    );
                                                    draw_block_icon(p, icon_rect, block);

                                                    // Item display name & category subtitle
                                                    p.text(
                                                        egui::pos2(
                                                            rect.center().x,
                                                            rect.max.y - 24.0,
                                                        ),
                                                        egui::Align2::CENTER_CENTER,
                                                        short_label(def.display_name, 16),
                                                        egui::FontId::proportional(11.5),
                                                        colors::HUESO,
                                                    );
                                                    p.text(
                                                        egui::pos2(
                                                            rect.center().x,
                                                            rect.max.y - 10.0,
                                                        ),
                                                        egui::Align2::CENTER_CENTER,
                                                        block_category(block).label(),
                                                        egui::FontId::monospace(9.5),
                                                        colors::HUESO_MUTED,
                                                    );

                                                    // Rich hover tooltip
                                                    resp.clone().on_hover_ui(|ui| {
                                                        ui.set_max_width(250.0);
                                                        ui.label(
                                                            egui::RichText::new(def.display_name)
                                                                .size(13.5)
                                                                .strong()
                                                                .color(colors::HUESO),
                                                        );
                                                        ui.label(
                                                            egui::RichText::new(format!(
                                                                "{}  ·  {}",
                                                                def.key,
                                                                block_category(block).label()
                                                            ))
                                                            .size(10.5)
                                                            .monospace()
                                                            .color(colors::BRONCE),
                                                        );
                                                        ui.add_space(3.0);
                                                        ui.label(
                                                            egui::RichText::new(block_description(
                                                                block,
                                                            ))
                                                            .size(11.5)
                                                            .color(colors::HUESO_MUTED),
                                                        );
                                                        ui.add_space(4.0);
                                                        ui.label(
                                                            egui::RichText::new(format!(
                                                                "Click → Equip to Slot {}  |  Keys 1–9 → Direct Assign",
                                                                active_slot + 1
                                                            ))
                                                            .size(10.5)
                                                            .monospace()
                                                            .color(colors::PATINA),
                                                        );
                                                    });

                                                    // Click equips into active hotbar slot
                                                    if resp.clicked() {
                                                        inventory.assign_slot(active_slot, block);
                                                        actions.push(InventoryAction::Equipped {
                                                            slot: active_slot,
                                                            block,
                                                        });
                                                    } else if hovered {
                                                        if let Some(target_slot) =
                                                            pressed_hotbar_digit
                                                        {
                                                            inventory
                                                                .assign_slot(target_slot, block);
                                                            actions.push(
                                                                InventoryAction::Equipped {
                                                                    slot: target_slot,
                                                                    block,
                                                                },
                                                            );
                                                        }
                                                    }
                                                }
                                            });
                                            ui.add_space(8.0);
                                        }
                                    });
                            }
                        });

                    ui.add_space(12.0);

                    // 4. Interactive 9-Slot Hotbar Assignment Dock
                    let active_block = inventory.selected_block(active_slot);
                    ui.horizontal(|ui| {
                        ui.label(
                            egui::RichText::new("HOTBAR SLOTS (1–9)")
                                .size(11.0)
                                .monospace()
                                .strong()
                                .color(colors::BRONCE),
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.label(
                                egui::RichText::new(format!(
                                    "Active Slot #{}: {}",
                                    active_slot + 1,
                                    active_block.def().display_name
                                ))
                                .size(11.5)
                                .monospace()
                                .color(colors::PATINA),
                            );
                        });
                    });
                    ui.add_space(6.0);

                    ui.horizontal(|ui| {
                        let slot_gap = 6.0;
                        let slot_size = ((modal_w - slot_gap * (HOTBAR_SIZE as f32 - 1.0))
                            / HOTBAR_SIZE as f32)
                            .clamp(46.0, 62.0);
                        ui.spacing_mut().item_spacing.x = slot_gap;
                        for i in 0..HOTBAR_SIZE {
                            let block = inventory.hotbar[i];
                            let is_sel = i == active_slot;
                            let (rect, resp) = ui.allocate_exact_size(
                                egui::vec2(slot_size, slot_size),
                                egui::Sense::click(),
                            );
                            let p = ui.painter();
                            p.rect_filled(
                                rect,
                                4.0,
                                if is_sel {
                                    colors::PIZARRA
                                } else if resp.hovered() {
                                    colors::PIZARRA_LIGHT
                                } else {
                                    colors::BASALTO_DEEP
                                },
                            );
                            p.rect_stroke(
                                rect,
                                4.0,
                                egui::Stroke::new(
                                    if is_sel { 2.0_f32 } else { 1.0_f32 },
                                    if is_sel {
                                        colors::PATINA
                                    } else if resp.hovered() {
                                        colors::BRONCE
                                    } else {
                                        colors::PIZARRA_LIGHT
                                    },
                                ),
                                egui::StrokeKind::Inside,
                            );

                            let icon_rect = rect.shrink(11.0);
                            draw_block_icon(p, icon_rect, block);

                            p.text(
                                rect.left_top() + egui::vec2(5.0, 3.0),
                                egui::Align2::LEFT_TOP,
                                format!("{}", i + 1),
                                egui::FontId::monospace(10.0),
                                if is_sel {
                                    colors::PATINA
                                } else {
                                    colors::HUESO_MUTED
                                },
                            );

                            let tooltip_name = block.def().display_name;
                            if resp
                                .on_hover_text(format!(
                                    "Slot {}: {} (click to target slot)",
                                    i + 1,
                                    tooltip_name
                                ))
                                .clicked()
                            {
                                actions.push(InventoryAction::SelectSlot(i));
                            }
                        }
                    });
                });
        });

    actions
}

fn short_label(name: &str, max_chars: usize) -> String {
    let count = name.chars().count();
    if count <= max_chars {
        name.to_string()
    } else {
        let mut s: String = name.chars().take(max_chars.saturating_sub(1)).collect();
        s.push('…');
        s
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_hotbar_has_nine_slots_and_preserves_lantern_slot_four() {
        let inv = InventoryState::default();
        assert_eq!(inv.hotbar.len(), 9);
        assert_eq!(inv.hotbar[4], BlockId::AMBER_LANTERN);
        assert!(inv.hotbar.contains(&BlockId::STONE_SLAB));
        assert!(inv.hotbar.contains(&BlockId::CARVED_PILLAR));
        assert!(inv.hotbar.contains(&BlockId::LANTERN_POST));
    }

    #[test]
    fn catalog_filtering_and_search_work() {
        let mut inv = InventoryState::default();
        assert_eq!(inventory_catalog().len(), 18);
        assert!(inventory_catalog().iter().all(|b| !b.is_micro_voxel()));
        assert_eq!(inv.filtered_items().len(), inventory_catalog().len());

        inv.category = InventoryCategory::Lighting;
        let lights = inv.filtered_items();
        assert!(lights.contains(&BlockId::AMBER_LANTERN));
        assert!(lights.contains(&BlockId::LANTERN_POST));
        assert!(!lights.contains(&BlockId::GRASS));

        inv.category = InventoryCategory::Sculpted;
        let sculpted = inv.filtered_items();
        for c in [
            BlockId::CARVED_PILLAR,
            BlockId::LANTERN_POST,
            BlockId::TIMBER_BEAM,
            BlockId::STONE_SLAB,
            BlockId::MOSSY_PLINTH,
        ] {
            assert!(sculpted.contains(&c));
        }

        inv.category = InventoryCategory::Nature;
        let nature = inv.filtered_items();
        for f in [
            BlockId::GRASS_TUFT,
            BlockId::FERN,
            BlockId::BLUEBELL,
            BlockId::MUSHROOM,
            BlockId::BRANCH_CLUSTER,
        ] {
            assert!(nature.contains(&f));
        }

        inv.category = InventoryCategory::All;
        inv.search = "lantern".to_string();
        let lantern_hits = inv.filtered_items();
        assert!(lantern_hits.contains(&BlockId::AMBER_LANTERN));
        assert!(lantern_hits.contains(&BlockId::LANTERN_POST));

        inv.search.clear();
        inv.assign_slot(7, BlockId::AMBER_LANTERN);
        assert_eq!(inv.selected_block(7), BlockId::AMBER_LANTERN);
    }
}
