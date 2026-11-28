use crate::block_icons::BlockIconCache;
use crate::ui_theme;
use devand_voxel::{BlockId, ItemCategory, ALL_INVENTORY_ITEMS, DEFAULT_HOTBAR_9};

/// Number of active slots on the player's hotbar (keys `1`–`9` + mouse wheel).
pub const HOTBAR_SIZE: usize = 9;

/// Minimalist 4-tab filter categories for Tessera's block & botanical catalog.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InventoryCategory {
    All,
    Terrain,
    Masonry,
    Nature,
}

impl InventoryCategory {
    pub const ALL: &'static [Self] = &[
        Self::All,
        Self::Terrain,
        Self::Masonry,
        Self::Nature,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::All => "All",
            Self::Terrain => "Terrain",
            Self::Masonry => "Masonry",
            Self::Nature => "Nature",
        }
    }
}

/// Action emitted by the Inventory overlay for the client to apply.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InventoryAction {
    #[allow(dead_code)]
    Close,
    SelectSlot(usize),
    Equipped { slot: usize, block: BlockId },
}

/// Default 9-slot hotbar layout spanning terrain, masonry, lighting, and sculpted architecture.
/// Preserves slot `4` = `BlockId::AMBER_LANTERN` for `--slot 4` captures.
pub fn default_hotbar() -> [BlockId; HOTBAR_SIZE] {
    DEFAULT_HOTBAR_9
}

/// Full catalog of blocks, placeable ground flora, and sculpted architectural composite blocks.
pub fn inventory_catalog() -> &'static [BlockId] {
    ALL_INVENTORY_ITEMS
}

/// Primary category for a block/item mapped cleanly onto the 4 minimalist tabs.
pub fn block_category(block: BlockId) -> InventoryCategory {
    match block.category() {
        ItemCategory::Terrain => InventoryCategory::Terrain,
        ItemCategory::Building | ItemCategory::MicroVoxels => InventoryCategory::Masonry,
        ItemCategory::Nature | ItemCategory::Lighting => InventoryCategory::Nature,
    }
}

/// Returns `true` if `block` belongs in `category`.
pub fn block_matches_category(block: BlockId, category: InventoryCategory) -> bool {
    match category {
        InventoryCategory::All => true,
        InventoryCategory::Terrain => block.category() == ItemCategory::Terrain,
        InventoryCategory::Masonry => {
            block.category() == ItemCategory::Building || block.is_composite()
        }
        InventoryCategory::Nature => {
            block.category() == ItemCategory::Nature || block.def().light_radius > 0.0
        }
    }
}

/// Concise atmospheric material note for each catalog block/item.
#[allow(dead_code)]
pub fn block_description(block: BlockId) -> &'static str {
    let def = block.def();
    match block {
        BlockId::GRASS => "Lush woodland turf crowned with sunlit meadow grass.",
        BlockId::DIRT => "Warm woodland forest loam dug from beneath the meadow.",
        BlockId::FOREST_PATH => "Packed sandy-ochre woodland trail accented with pebbles and leaves.",
        BlockId::STONE => "Dressed pale limestone ashlar for walls, arches, and courtyards.",
        BlockId::MOSSY_STONE => "Weathered ruin limestone softened with sunlit sage-emerald moss.",
        BlockId::WOOD => "Sturdy honey-oak timber log with natural bark grain and heartwood rings.",
        BlockId::AMBER_LANTERN => {
            "Wrought-iron lantern casting 15.5 m warm candle-amber point light."
        }
        BlockId::BRANCH_CLUSTER => "Sculpted woodland oak branch with layered foliage canopy.",
        BlockId::WATER => "Clear reflective aquamarine water with animated ripples and buoyancy.",
        BlockId::GRASS_TUFT => "Swaying woodland meadow grass tuft – harvest and plant anywhere.",
        BlockId::FERN => "Delicate arching woodland fern frond with instant zero-lag harvest.",
        BlockId::BLUEBELL => "Periwinkle-sky nodding bluebell blossom cluster for forest clearings.",
        BlockId::MUSHROOM => "Spotted terracotta woodland toadstool trio thriving by mossy roots.",
        BlockId::CARVED_PILLAR => "Fluted carved stone column with stepped plinth and capital.",
        BlockId::LANTERN_POST => "Sculpted stone lantern post casting 14.5 m warm amber light.",
        BlockId::TIMBER_BEAM => "Sturdy oak architectural crossbeam with corner brackets.",
        BlockId::STONE_SLAB => "Solid half-height 0.5 m carved limestone slab for steps and ledges.",
        BlockId::MOSSY_PLINTH => "Weathered tiered ruin plinth crowned with emerald woodland moss.",
        _ => {
            if block.is_composite() {
                "Sculpted architectural composite block."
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

/// Persistent client inventory, 9-slot hotbar, and Story Mode survival stack counts.
pub struct InventoryState {
    pub open: bool,
    pub category: InventoryCategory,
    pub search: String,
    pub search_focused: bool,
    pub hotbar: [BlockId; HOTBAR_SIZE],
    pub is_story_mode: bool,
    pub survival_counts: [u32; 32],
    pub dragging_block: Option<BlockId>,
}

impl Default for InventoryState {
    fn default() -> Self {
        Self {
            open: false,
            category: InventoryCategory::All,
            search: String::new(),
            search_focused: false,
            hotbar: default_hotbar(),
            is_story_mode: false,
            survival_counts: [0; 32],
            dragging_block: None,
        }
    }
}

impl InventoryState {
    pub fn open(&mut self) {
        self.open = true;
        self.search_focused = false;
        self.dragging_block = None;
    }

    pub fn close(&mut self) {
        self.open = false;
        self.search_focused = false;
        self.dragging_block = None;
    }

    #[inline]
    pub fn selected_block(&self, selected_slot: usize) -> BlockId {
        self.hotbar[selected_slot.min(HOTBAR_SIZE - 1)]
    }

    /// Returns the effective held block for `selected_slot`: yields `BlockId::AIR` whenever the
    /// slot is empty or when Story Mode has `0` items left for that block, so the player displays
    /// their real empty hand instead of holding a ghost block.
    #[inline]
    pub fn effective_held_block(&self, selected_slot: usize) -> BlockId {
        let block = self.selected_block(selected_slot);
        if block.is_air() || (self.is_story_mode && self.count_for(block) == 0) {
            BlockId::AIR
        } else {
            block
        }
    }

    pub fn assign_slot(&mut self, slot: usize, block: BlockId) {
        if slot < HOTBAR_SIZE {
            self.hotbar[slot] = block;
        }
    }

    /// Returns the carried survival stack count for `block` (indexed by `block.0`).
    #[inline]
    pub fn count_for(&self, block: BlockId) -> u32 {
        self.survival_counts
            .get(block.0 as usize)
            .copied()
            .unwrap_or(0)
    }

    /// Updates the carried survival stack count for `block`.
    #[inline]
    pub fn set_count(&mut self, block: BlockId, count: u32) {
        if let Some(slot) = self.survival_counts.get_mut(block.0 as usize) {
            *slot = count;
        }
    }

    /// Returns `true` if the block can be equipped in the current game mode.
    #[inline]
    fn can_equip(&self, block: BlockId) -> bool {
        !self.is_story_mode || self.count_for(block) > 0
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

/// Delegates directly to `BlockIconCache` so all hotbar & inventory surfaces draw crisp
/// `64x64` 3D isometric PBR pixel-art block thumbnails.
#[allow(dead_code)]
#[inline]
pub fn draw_block_icon(
    ui: &egui::Ui,
    rect: egui::Rect,
    block: BlockId,
    icon_cache: &mut BlockIconCache,
) {
    icon_cache.paint_icon(ui, rect, block, egui::Color32::WHITE);
}

/// Renders Tessera's minimalist smoked-obsidian 9-column Inventory (`E` / `I`):
/// - Clean 4-tab filter bar + compact `144 px` `Filter...` input
/// - 9-column icon-only grid (`48×48` slots, `38×38` real 3D isometric `BlockIconCache` icons)
/// - Single centered item name line
/// - `1 px` hairline + 1:1 aligned 9-slot hotbar row
///
/// Only called during `ScreenState::Playing` when `inventory.open` is true.
pub fn draw_inventory_overlay(
    ctx: &egui::Context,
    inventory: &mut InventoryState,
    selected_slot: usize,
    icon_cache: &mut BlockIconCache,
) -> Vec<InventoryAction> {
    let mut actions = Vec::new();
    let active_slot = selected_slot.min(HOTBAR_SIZE - 1);
    let screen = ctx.screen_rect();

    // Soft subtle vignette over the live world
    let bg_painter = ctx.layer_painter(egui::LayerId::new(
        egui::Order::Middle,
        egui::Id::new("inventory_vignette_backdrop"),
    ));
    ui_theme::paint_radial_vignette(&bg_painter, screen, 118);

    // Digit keys 1..=9 for instant hover-assign (only when search field is NOT focused)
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

    let pointer_released = ctx.input(|i| i.pointer.any_released());
    let pointer_pos = ctx.input(|i| i.pointer.hover_pos());

    let filtered = inventory.filtered_items();
    let active_block = inventory.selected_block(active_slot);
    let mut hovered_block: Option<BlockId> = None;

    // 9 columns * 48px + 8 gaps * 6px = 480px inner width (+ 18px*2 padding = 516px total)
    const COLS: usize = HOTBAR_SIZE;
    const SLOT_SIZE: f32 = 48.0;
    const SLOT_GAP: f32 = 6.0;
    const ICON_SIZE_PX: f32 = 38.0;
    const INNER_W: f32 = (COLS as f32) * SLOT_SIZE + ((COLS - 1) as f32) * SLOT_GAP;

    egui::Area::new(egui::Id::new("tessera_inventory_modal"))
        .order(egui::Order::Foreground)
        .movable(false)
        .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
        .show(ctx, |ui| {
            let modal_bg_slot = ui.painter().add(egui::Shape::Noop);

            let modal_resp = egui::Frame::NONE
                .inner_margin(egui::Margin::symmetric(18, 16))
                .show(ui, |ui| {
                    ui.vertical(|ui| {
                        ui.set_width(INNER_W);
                        ui.set_max_width(INNER_W);
                        ui.spacing_mut().item_spacing.y = 10.0;

                        // ----------------------------------------------------
                        // 1. CLEAN TOP BAR: 4 Minimal Filter Tabs + 144px Search
                        // ----------------------------------------------------
                        ui.horizontal(|ui| {
                            ui.set_width(INNER_W);
                            ui.spacing_mut().item_spacing.x = 4.0;
                            for &cat in InventoryCategory::ALL {
                                let active = inventory.category == cat;
                                if minimal_filter_tab(ui, cat.label(), active).clicked() {
                                    inventory.category = cat;
                                }
                            }

                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    const SEARCH_W: f32 = 144.0;
                                    let search_bg_slot = ui.painter().add(egui::Shape::Noop);
                                    let search_resp = egui::Frame::NONE
                                        .inner_margin(egui::Margin::symmetric(8, 4))
                                        .show(ui, |ui| {
                                            ui.set_width(SEARCH_W - 16.0);
                                            ui.horizontal(|ui| {
                                                ui.spacing_mut().item_spacing.x = 5.0;
                                                let (mag_rect, _) = ui.allocate_exact_size(
                                                    egui::vec2(11.0, 12.0),
                                                    egui::Sense::hover(),
                                                );
                                                paint_search_icon(
                                                    ui.painter(),
                                                    mag_rect.center(),
                                                    if inventory.search_focused {
                                                        ui_theme::PATINA
                                                    } else {
                                                        ui_theme::HUESO_DIM
                                                    },
                                                );
                                                let has_text = !inventory.search.is_empty();
                                                let edit_w = if has_text { 92.0 } else { 108.0 };
                                                let edit = egui::TextEdit::singleline(
                                                    &mut inventory.search,
                                                )
                                                .desired_width(edit_w)
                                                .font(ui_theme::font_regular(12.0))
                                                .text_color(ui_theme::HUESO)
                                                .frame(false)
                                                .hint_text("Filter...");
                                                let resp = ui.add(edit);
                                                inventory.search_focused = resp.has_focus();

                                                if has_text {
                                                    let (clr_rect, clr_resp) =
                                                        ui.allocate_exact_size(
                                                            egui::vec2(12.0, 12.0),
                                                            egui::Sense::click(),
                                                        );
                                                    if clr_resp.hovered() {
                                                        ui.ctx().set_cursor_icon(
                                                            egui::CursorIcon::PointingHand,
                                                        );
                                                    }
                                                    paint_clear_x(
                                                        ui.painter(),
                                                        clr_rect.center(),
                                                        if clr_resp.hovered() {
                                                            ui_theme::HUESO
                                                        } else {
                                                            ui_theme::HUESO_DIM
                                                        },
                                                    );
                                                    if clr_resp.clicked() {
                                                        inventory.search.clear();
                                                    }
                                                }
                                            });
                                        });
                                    let srect = search_resp.response.rect;
                                    let sborder = if inventory.search_focused {
                                        ui_theme::with_alpha(ui_theme::PATINA, 165)
                                    } else {
                                        egui::Color32::from_rgba_unmultiplied(255, 255, 255, 22)
                                    };
                                    ui.painter().set(
                                        search_bg_slot,
                                        egui::Shape::Vec(vec![
                                            egui::Shape::rect_filled(
                                                srect,
                                                egui::CornerRadius::same(6),
                                                ui_theme::with_alpha(ui_theme::BASALTO_DEEP, 210),
                                            ),
                                            egui::Shape::rect_stroke(
                                                srect,
                                                egui::CornerRadius::same(6),
                                                egui::Stroke::new(1.0_f32, sborder),
                                                egui::StrokeKind::Inside,
                                            ),
                                        ]),
                                    );
                                },
                            );
                        });

                        // ----------------------------------------------------
                        // 2. 9-COLUMN ICON-ONLY GRID (aligned 1:1 with hotbar)
                        // ----------------------------------------------------
                        let grid_min_h = SLOT_SIZE * 2.0 + SLOT_GAP;
                        ui.allocate_ui_with_layout(
                            egui::vec2(INNER_W, grid_min_h),
                            egui::Layout::top_down(egui::Align::Min),
                            |ui| {
                                ui.set_width(INNER_W);
                                ui.set_min_height(grid_min_h);
                                ui.spacing_mut().item_spacing.y = SLOT_GAP;

                                if filtered.is_empty() {
                                    ui.vertical_centered(|ui| {
                                        ui.add_space(38.0);
                                        ui.label(
                                            egui::RichText::new("No matching blocks")
                                                .font(ui_theme::font_regular(12.5))
                                                .color(ui_theme::HUESO_DIM),
                                        );
                                    });
                                } else {
                                    for row in filtered.chunks(COLS) {
                                        ui.horizontal(|ui| {
                                            ui.spacing_mut().item_spacing.x = SLOT_GAP;
                                            for &block in row {
                                                let available = inventory.can_equip(block);
                                                let count = inventory.count_for(block);
                                                let is_active =
                                                    inventory.hotbar[active_slot] == block;

                                                let (rect, resp) = ui.allocate_exact_size(
                                                    egui::vec2(SLOT_SIZE, SLOT_SIZE),
                                                    egui::Sense::click_and_drag(),
                                                );
                                                let hovered = resp.hovered();
                                                if hovered {
                                                    hovered_block = Some(block);
                                                    if available {
                                                        ui.ctx().set_cursor_icon(
                                                            egui::CursorIcon::PointingHand,
                                                        );
                                                    }
                                                }

                                                let p = ui.painter();
                                                let fill = if hovered && available {
                                                    egui::Color32::from_rgba_unmultiplied(
                                                        255, 255, 255, 18,
                                                    )
                                                } else if is_active {
                                                    ui_theme::with_alpha(ui_theme::PIZARRA, 210)
                                                } else {
                                                    ui_theme::with_alpha(
                                                        ui_theme::BASALTO_DEEP,
                                                        186,
                                                    )
                                                };
                                                let border = if is_active {
                                                    ui_theme::with_alpha(ui_theme::PATINA, 200)
                                                } else if hovered && available {
                                                    ui_theme::with_alpha(ui_theme::HUESO, 120)
                                                } else {
                                                    egui::Color32::from_rgba_unmultiplied(
                                                        255, 255, 255, 16,
                                                    )
                                                };

                                                p.rect_filled(
                                                    rect,
                                                    egui::CornerRadius::same(5),
                                                    fill,
                                                );
                                                p.rect_stroke(
                                                    rect,
                                                    egui::CornerRadius::same(5),
                                                    egui::Stroke::new(
                                                        if is_active { 1.25_f32 } else { 1.0_f32 },
                                                        border,
                                                    ),
                                                    egui::StrokeKind::Inside,
                                                );

                                                let tint = if available {
                                                    egui::Color32::WHITE
                                                } else {
                                                    egui::Color32::from_rgba_unmultiplied(
                                                        255, 255, 255, 90,
                                                    )
                                                };
                                                let icon_rect = egui::Rect::from_center_size(
                                                    rect.center(),
                                                    egui::vec2(ICON_SIZE_PX, ICON_SIZE_PX),
                                                );
                                                icon_cache.paint_icon(ui, icon_rect, block, tint);

                                                if inventory.is_story_mode && count > 0 {
                                                    paint_stack_count(p, rect, count);
                                                }

                                                if available {
                                                    if resp.drag_started() {
                                                        inventory.dragging_block = Some(block);
                                                    }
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
                                            }
                                        });
                                    }
                                }
                            },
                        );

                        // ----------------------------------------------------
                        // 3. MINIMAL 1-LINE CENTERED ITEM NAME (zero pills/lore)
                        // ----------------------------------------------------
                        let mut hotbar_hovered: Option<BlockId> = None;

                        // Reserve single-line label slot; filled after hotbar hover check too?
                        // Draw right below grid using grid hover or active slot!
                        let label_slot = ui.painter().add(egui::Shape::Noop);
                        let (name_rect, _) = ui.allocate_exact_size(
                            egui::vec2(INNER_W, 18.0),
                            egui::Sense::hover(),
                        );

                        // ----------------------------------------------------
                        // 4. 1px HAIRLINE + ALIGNED 9-SLOT HOTBAR ROW
                        // ----------------------------------------------------
                        let (rule_rect, _) =
                            ui.allocate_exact_size(egui::vec2(INNER_W, 1.0), egui::Sense::hover());
                        ui.painter().line_segment(
                            [
                                egui::pos2(rule_rect.min.x, rule_rect.center().y),
                                egui::pos2(rule_rect.max.x, rule_rect.center().y),
                            ],
                            egui::Stroke::new(
                                1.0_f32,
                                egui::Color32::from_rgba_unmultiplied(241, 233, 214, 22),
                            ),
                        );

                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = SLOT_GAP;
                            for i in 0..HOTBAR_SIZE {
                                let block = inventory.hotbar[i];
                                let is_empty = block.is_air();
                                let is_sel = i == active_slot;
                                let available = !is_empty && inventory.can_equip(block);
                                let count = if is_empty { 0 } else { inventory.count_for(block) };

                                let (rect, resp) = ui.allocate_exact_size(
                                    egui::vec2(SLOT_SIZE, SLOT_SIZE),
                                    egui::Sense::click(),
                                );
                                let hovered = resp.hovered();
                                let drop_hover = inventory.dragging_block.is_some()
                                    && pointer_pos.is_some_and(|pt| rect.contains(pt));
                                if hovered {
                                    if !is_empty {
                                        hotbar_hovered = Some(block);
                                    }
                                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                                }

                                let p = ui.painter();
                                let fill = if drop_hover {
                                    ui_theme::with_alpha(ui_theme::PATINA, 40)
                                } else if is_sel {
                                    ui_theme::with_alpha(ui_theme::PIZARRA, 225)
                                } else if hovered {
                                    egui::Color32::from_rgba_unmultiplied(255, 255, 255, 16)
                                } else {
                                    ui_theme::with_alpha(ui_theme::BASALTO_DEEP, 200)
                                };
                                let border = if is_sel || drop_hover {
                                    ui_theme::PATINA
                                } else if hovered {
                                    ui_theme::with_alpha(ui_theme::HUESO, 120)
                                } else {
                                    egui::Color32::from_rgba_unmultiplied(255, 255, 255, 18)
                                };

                                p.rect_filled(rect, egui::CornerRadius::same(5), fill);
                                p.rect_stroke(
                                    rect,
                                    egui::CornerRadius::same(5),
                                    egui::Stroke::new(
                                        if is_sel || drop_hover { 1.4_f32 } else { 1.0_f32 },
                                        border,
                                    ),
                                    egui::StrokeKind::Inside,
                                );

                                if !is_empty {
                                    let tint = if available {
                                        egui::Color32::WHITE
                                    } else {
                                        egui::Color32::from_rgba_unmultiplied(255, 255, 255, 90)
                                    };
                                    let icon_rect = egui::Rect::from_center_size(
                                        rect.center() + egui::vec2(0.0, 1.0),
                                        egui::vec2(ICON_SIZE_PX, ICON_SIZE_PX),
                                    );
                                    icon_cache.paint_icon(ui, icon_rect, block, tint);
                                }

                                // Crisp tiny dim corner digit (1..9)
                                p.text(
                                    rect.left_top() + egui::vec2(4.0, 2.5),
                                    egui::Align2::LEFT_TOP,
                                    format!("{}", i + 1),
                                    ui_theme::font_mono(9.0),
                                    if is_sel {
                                        ui_theme::PATINA
                                    } else {
                                        ui_theme::with_alpha(ui_theme::HUESO_DIM, 155)
                                    },
                                );

                                if inventory.is_story_mode && !is_empty && count > 0 {
                                    paint_stack_count(p, rect, count);
                                }

                                if drop_hover && pointer_released {
                                    if let Some(drag_blk) = inventory.dragging_block.take() {
                                        if inventory.can_equip(drag_blk) {
                                            inventory.assign_slot(i, drag_blk);
                                            actions.push(InventoryAction::Equipped {
                                                slot: i,
                                                block: drag_blk,
                                            });
                                        }
                                    }
                                } else if resp.secondary_clicked() {
                                    inventory.assign_slot(i, BlockId::AIR);
                                    actions.push(InventoryAction::Equipped {
                                        slot: i,
                                        block: BlockId::AIR,
                                    });
                                } else if resp.clicked() {
                                    actions.push(InventoryAction::SelectSlot(i));
                                }
                            }
                        });

                        // Paint minimal centered 1-line block name into the reserved slot (omit for AIR)
                        let display_block = hovered_block.or(hotbar_hovered).unwrap_or(active_block);
                        if !display_block.is_air() {
                            let name_galley = ui.painter().layout_no_wrap(
                                display_block.def().display_name.to_string(),
                                ui_theme::font_regular(13.0),
                                ui_theme::HUESO,
                            );
                            let gpos = egui::pos2(
                                name_rect.center().x - name_galley.size().x * 0.5,
                                name_rect.center().y - name_galley.size().y * 0.5,
                            );
                            ui.painter().set(
                                label_slot,
                                egui::Shape::galley(gpos, name_galley, ui_theme::HUESO),
                            );
                        }
                    });
                });

            // Paint understated smoked-obsidian 6px rounded panel behind contents (zero sci-fi slop!)
            let mrect = modal_resp.response.rect;
            let radius = egui::CornerRadius::same(6);
            let mut mshapes = Vec::with_capacity(5);
            for &(expand, alpha) in &[(8.0_f32, 16_u8), (3.0_f32, 36_u8)] {
                mshapes.push(egui::Shape::rect_filled(
                    mrect.expand(expand).translate(egui::vec2(0.0, expand * 0.35)),
                    egui::CornerRadius::same((6.0 + expand * 0.4).round() as u8),
                    ui_theme::with_alpha(ui_theme::BASALTO_DEEP, alpha),
                ));
            }
            mshapes.push(egui::Shape::rect_filled(
                mrect,
                radius,
                ui_theme::with_alpha(ui_theme::BASALTO, 236),
            ));
            mshapes.push(egui::Shape::line_segment(
                [
                    egui::pos2(mrect.min.x + 6.0, mrect.min.y + 1.0),
                    egui::pos2(mrect.max.x - 6.0, mrect.min.y + 1.0),
                ],
                egui::Stroke::new(1.0_f32, egui::Color32::from_rgba_unmultiplied(255, 255, 255, 16)),
            ));
            mshapes.push(egui::Shape::rect_stroke(
                mrect,
                radius,
                egui::Stroke::new(1.0_f32, egui::Color32::from_rgba_unmultiplied(255, 255, 255, 22)),
                egui::StrokeKind::Inside,
            ));
            ui.painter().set(modal_bg_slot, egui::Shape::Vec(mshapes));

            // Floating 3D block icon while dragging from catalog -> hotbar
            if let Some(drag_blk) = inventory.dragging_block {
                if pointer_released {
                    inventory.dragging_block = None;
                } else if let Some(pos) = pointer_pos {
                    let ghost = egui::Rect::from_center_size(pos, egui::vec2(44.0, 44.0));
                    let top_painter = ctx.layer_painter(egui::LayerId::new(
                        egui::Order::Tooltip,
                        egui::Id::new("inventory_drag_ghost"),
                    ));
                    let tex_id = icon_cache.icon_for(ctx, drag_blk);
                    top_painter.image(
                        tex_id,
                        ghost,
                        egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                        egui::Color32::from_rgba_unmultiplied(255, 255, 255, 230),
                    );
                }
            }
        });

    actions
}

/// Understated 6px-rounded minimalist filter tab pill (transparent at rest, soft smoked slate active).
fn minimal_filter_tab(ui: &mut egui::Ui, label: &str, active: bool) -> egui::Response {
    let font = if active {
        ui_theme::font_semibold(12.0)
    } else {
        ui_theme::font_regular(12.0)
    };
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_owned(), font.clone(), ui_theme::HUESO);
    let desired = egui::vec2((galley.size().x + 18.0).max(42.0), 26.0);
    let (rect, resp) = ui.allocate_exact_size(desired, egui::Sense::click());
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }

    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        let fill = if active {
            egui::Color32::from_rgba_unmultiplied(255, 255, 255, 16)
        } else if resp.hovered() {
            egui::Color32::from_rgba_unmultiplied(255, 255, 255, 9)
        } else {
            egui::Color32::TRANSPARENT
        };
        if fill != egui::Color32::TRANSPARENT {
            p.rect_filled(rect, egui::CornerRadius::same(6), fill);
        }
        if active {
            p.rect_stroke(
                rect,
                egui::CornerRadius::same(6),
                egui::Stroke::new(1.0_f32, ui_theme::with_alpha(ui_theme::PATINA, 120)),
                egui::StrokeKind::Inside,
            );
        }
        let col = if active {
            ui_theme::HUESO
        } else if resp.hovered() {
            ui_theme::lerp_color(ui_theme::HUESO_DIM, ui_theme::HUESO, 0.7)
        } else {
            ui_theme::HUESO_DIM
        };
        p.text(
            rect.center(),
            egui::Align2::CENTER_CENTER,
            label,
            font,
            col,
        );
    }

    resp
}

/// Crisp tiny bottom-right stack count with 1px dark drop shadow for Story Mode survival stacks.
fn paint_stack_count(painter: &egui::Painter, slot_rect: egui::Rect, count: u32) {
    let text = if count > 999 {
        "999+".to_string()
    } else {
        count.to_string()
    };
    let pos = slot_rect.right_bottom() - egui::vec2(3.5, 2.5);
    let font = ui_theme::font_mono(9.5);
    painter.text(
        pos + egui::vec2(1.0, 1.0),
        egui::Align2::RIGHT_BOTTOM,
        &text,
        font.clone(),
        egui::Color32::from_rgba_unmultiplied(8, 12, 14, 215),
    );
    painter.text(
        pos,
        egui::Align2::RIGHT_BOTTOM,
        &text,
        font,
        ui_theme::HUESO,
    );
}

/// Pure-vector magnifying glass glyph (strict glyph hygiene — zero tofu risk).
fn paint_search_icon(painter: &egui::Painter, center: egui::Pos2, color: egui::Color32) {
    let lens = center + egui::vec2(-1.2, -1.2);
    painter.circle_stroke(lens, 3.4, egui::Stroke::new(1.2_f32, color));
    painter.line_segment(
        [lens + egui::vec2(2.4, 2.4), lens + egui::vec2(5.0, 5.0)],
        egui::Stroke::new(1.3_f32, color),
    );
}

/// Pure-vector clear `x` glyph (strict glyph hygiene — zero tofu risk).
fn paint_clear_x(painter: &egui::Painter, center: egui::Pos2, color: egui::Color32) {
    let r = 3.0_f32;
    let stroke = egui::Stroke::new(1.3_f32, color);
    painter.line_segment(
        [center + egui::vec2(-r, -r), center + egui::vec2(r, r)],
        stroke,
    );
    painter.line_segment(
        [center + egui::vec2(r, -r), center + egui::vec2(-r, r)],
        stroke,
    );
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
    fn catalog_filtering_search_and_story_mode_counts_work() {
        let mut inv = InventoryState::default();
        assert_eq!(inventory_catalog().len(), 18);
        assert!(inventory_catalog().iter().all(|b| !b.is_micro_voxel()));
        assert_eq!(inv.filtered_items().len(), inventory_catalog().len());

        // Every catalog block belongs to at least one specific category tab
        for &b in inventory_catalog() {
            assert!(
                [
                    InventoryCategory::Terrain,
                    InventoryCategory::Masonry,
                    InventoryCategory::Nature,
                ]
                .iter()
                .any(|&cat| block_matches_category(b, cat)),
                "Block {:?} matched no specific category tab",
                b
            );
        }

        inv.category = InventoryCategory::Masonry;
        let masonry = inv.filtered_items();
        for b in [
            BlockId::STONE,
            BlockId::MOSSY_STONE,
            BlockId::WOOD,
            BlockId::CARVED_PILLAR,
            BlockId::LANTERN_POST,
            BlockId::TIMBER_BEAM,
            BlockId::STONE_SLAB,
            BlockId::MOSSY_PLINTH,
        ] {
            assert!(masonry.contains(&b));
        }
        assert!(!masonry.contains(&BlockId::GRASS));

        inv.category = InventoryCategory::Nature;
        let nature = inv.filtered_items();
        for f in [
            BlockId::GRASS_TUFT,
            BlockId::FERN,
            BlockId::BLUEBELL,
            BlockId::MUSHROOM,
            BlockId::BRANCH_CLUSTER,
            BlockId::AMBER_LANTERN,
            BlockId::LANTERN_POST,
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

        // Story Mode survival stack count API + effective_held_block empty-hand rules
        assert_eq!(inv.count_for(BlockId::STONE), 0);
        inv.assign_slot(2, BlockId::STONE);
        assert_eq!(inv.effective_held_block(2), BlockId::STONE);
        inv.is_story_mode = true;
        assert!(!inv.can_equip(BlockId::STONE));
        assert_eq!(
            inv.effective_held_block(2),
            BlockId::AIR,
            "Zero-count slot in Story mode must resolve to AIR (empty hand)"
        );
        inv.set_count(BlockId::STONE, 12);
        assert_eq!(inv.count_for(BlockId::STONE), 12);
        assert!(inv.can_equip(BlockId::STONE));
        assert_eq!(inv.effective_held_block(2), BlockId::STONE);

        // Cleared slot (BlockId::AIR) resolves to AIR in both Story and Freeplay
        inv.assign_slot(2, BlockId::AIR);
        assert_eq!(inv.effective_held_block(2), BlockId::AIR);
        inv.is_story_mode = false;
        assert_eq!(inv.effective_held_block(2), BlockId::AIR);
    }

    #[test]
    fn inventory_modal_renders_compact_minimalist_grid_within_560px() {
        let ctx = egui::Context::default();
        ui_theme::install_tessera_theme(&ctx);
        let mut inv = InventoryState::default();
        inv.open();
        let mut icon_cache = BlockIconCache::new();

        let make_input = || egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::pos2(0.0, 0.0),
                egui::vec2(1280.0, 720.0),
            )),
            ..Default::default()
        };
        let out1 = ctx.run(make_input(), |ctx| {
            let actions = draw_inventory_overlay(ctx, &mut inv, 4, &mut icon_cache);
            assert!(actions.is_empty());
        });
        assert!(
            !out1.textures_delta.set.is_empty(),
            "Expected 3D isometric BlockIconCache textures to be uploaded"
        );
        let mut modal_rect = egui::Rect::NOTHING;
        let out2 = ctx.run(make_input(), |ctx| {
            let actions = draw_inventory_overlay(ctx, &mut inv, 4, &mut icon_cache);
            assert!(actions.is_empty());
            if let Some(r) = ctx.memory(|m| m.area_rect(egui::Id::new("tessera_inventory_modal"))) {
                modal_rect = r;
            }
        });
        assert!(!out2.shapes.is_empty(), "Expected minimalist inventory shapes");
        assert!(
            modal_rect.width() > 480.0 && modal_rect.width() <= 560.0,
            "Minimalist inventory width {:.1} must stay compact (<= 560.0)",
            modal_rect.width()
        );
        assert!(
            modal_rect.height() > 210.0 && modal_rect.height() <= 360.0,
            "Minimalist inventory height {:.1} must stay compact (<= 360.0)",
            modal_rect.height()
        );
        assert!(
            modal_rect.min.x >= 320.0 && modal_rect.max.x <= 960.0,
            "Minimalist inventory {:?} must stay cleanly centered inside 1280px screen",
            modal_rect
        );
    }
}
