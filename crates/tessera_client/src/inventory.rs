use crate::block_icons::BlockIconCache;
use crate::ui_theme;
use devand_voxel::{BlockId, ItemCategory, ALL_INVENTORY_ITEMS, DEFAULT_HOTBAR_9};
use tessera_sim::{
    ItemStack, TesseraSim, BACKPACK_SLOTS, HOTBAR_SLOTS, MAX_ITEM_STACK,
};

/// Number of active slots on the player's hotbar (keys `1`–`9` + mouse wheel).
pub const HOTBAR_SIZE: usize = HOTBAR_SLOTS;
/// Number of slots in the `3×9` backpack storage grid.
pub const BACKPACK_SIZE: usize = BACKPACK_SLOTS;

/// Minimalist 4-tab filter categories for Tessera's block & item catalog.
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
            Self::All => "Todo",
            Self::Terrain => "Terreno",
            Self::Masonry => "Construcción",
            Self::Nature => "Naturaleza",
        }
    }
}

/// Slot reference inside either the `1×9` hotbar or `3×9` backpack.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SlotTarget {
    Hotbar(usize),
    Backpack(usize),
}

/// Action emitted by the Inventory overlay for the client/simulation to commit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InventoryAction {
    #[allow(dead_code)]
    Close,
    SetHotbarSlot {
        slot: usize,
        stack: Option<ItemStack>,
    },
    SetBackpackSlot {
        slot: usize,
        stack: Option<ItemStack>,
    },
    QuickMove(SlotTarget),
    DropStack(ItemStack),
}

/// Default 9-slot Freeplay palette layout.
#[allow(dead_code)]
pub fn default_hotbar() -> [BlockId; HOTBAR_SIZE] {
    DEFAULT_HOTBAR_9
}

/// Full catalog of blocks, flora, sculpted composites & craft items.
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
pub fn block_description(block: BlockId) -> &'static str {
    let def = block.def();
    match block {
        BlockId::GRASS => "Césped vivo del claro coronado de hierba fresca.",
        BlockId::DIRT => "Tierra fértil del bosque bajo la pradera.",
        BlockId::FOREST_PATH => "Sendero apisonado de arena ocre y hojarasca dorada.",
        BlockId::STONE => "Caliza tallada lista para muros, arcos y patios.",
        BlockId::MOSSY_STONE => "Sillería antigua cubierta de musgo esmeralda.",
        BlockId::WOOD => "Tronco robusto de roble con veta natural.",
        BlockId::AMBER_LANTERN => "Farol de hierro forjado que emite luz ámbar cálida (15.5 m).",
        BlockId::BRANCH_CLUSTER => "Rama frondosa de árbol que al romperse suelta palos y hojas.",
        BlockId::WATER => "Agua cristalina con flujo y física tipo Minecraft.",
        BlockId::GRASS_TUFT => "Matojo silvestre cosechable y replantable.",
        BlockId::FERN => "Helecho arqueado de sotobosque.",
        BlockId::BLUEBELL => "Campanilla azul cobalto de los claros.",
        BlockId::MUSHROOM => "Seta roja moteada junto a raíces húmedas.",
        BlockId::CARVED_PILLAR => "Columna de piedra estriada con basa y capitel.",
        BlockId::LANTERN_POST => "Poste de piedra tallada con farol ámbar integrado.",
        BlockId::TIMBER_BEAM => "Viga estructural de roble con ménsulas laterales.",
        BlockId::STONE_SLAB => "Media losa tallada de 0.5 m para escalones y cornisas.",
        BlockId::MOSSY_PLINTH => "Pedestal escalonado antiguo cubierto de musgo.",
        BlockId::STICK => "Palo de madera obtenido al romper ramas o copas de árboles.",
        _ => {
            if block.is_composite() {
                "Bloque arquitectónico esculpido."
            } else if def.light_radius > 0.0 {
                "Fuente luminosa que ilumina interiores oscuros."
            } else if block.is_flora() {
                "Flora natural cosechable."
            } else if block.is_item_only() {
                "Artículo recolectado para el inventario."
            } else {
                "Bloque de construcción de Tessera."
            }
        }
    }
}

/// Client-side slot-backed inventory mirror & drag/cursor state synchronized with `TesseraSim`.
pub struct InventoryState {
    pub open: bool,
    pub category: InventoryCategory,
    pub search: String,
    pub search_focused: bool,
    pub hotbar: [Option<ItemStack>; HOTBAR_SIZE],
    pub backpack: [Option<ItemStack>; BACKPACK_SIZE],
    pub is_story_mode: bool,
    pub cursor_stack: Option<ItemStack>,
}

impl Default for InventoryState {
    fn default() -> Self {
        Self {
            open: false,
            category: InventoryCategory::All,
            search: String::new(),
            search_focused: false,
            hotbar: [None; HOTBAR_SIZE],
            backpack: [None; BACKPACK_SIZE],
            is_story_mode: false,
            cursor_stack: None,
        }
    }
}

impl InventoryState {
    pub fn open(&mut self) {
        self.open = true;
        self.search_focused = false;
    }

    pub fn close(&mut self) -> Option<ItemStack> {
        self.open = false;
        self.search_focused = false;
        self.cursor_stack.take()
    }

    /// Synchronizes all `9` hotbar slots and `27` backpack slots from authoritative `TesseraSim`.
    pub fn sync_from_sim(&mut self, sim: &TesseraSim) {
        self.is_story_mode = sim.game_mode().is_story();
        self.hotbar = sim.hotbar;
        self.backpack = sim.backpack;
    }

    #[inline]
    pub fn slot_stack(&self, target: SlotTarget) -> Option<ItemStack> {
        match target {
            SlotTarget::Hotbar(i) => self.hotbar.get(i).copied().flatten(),
            SlotTarget::Backpack(i) => self.backpack.get(i).copied().flatten(),
        }
        .filter(|s| s.count > 0 && !s.item.is_air())
    }

    pub fn set_slot_stack(&mut self, target: SlotTarget, stack: Option<ItemStack>) {
        let clean = stack.and_then(|s| ItemStack::sanitized(s.item, s.count));
        match target {
            SlotTarget::Hotbar(i) => {
                if let Some(cell) = self.hotbar.get_mut(i) {
                    *cell = clean;
                }
            }
            SlotTarget::Backpack(i) => {
                if let Some(cell) = self.backpack.get_mut(i) {
                    *cell = clean;
                }
            }
        }
    }

    #[inline]
    pub fn selected_stack(&self, selected_slot: usize) -> Option<ItemStack> {
        self.hotbar
            .get(selected_slot.min(HOTBAR_SIZE - 1))
            .copied()
            .flatten()
            .filter(|s| s.count > 0 && !s.item.is_air())
    }

    /// Returns the held item in `selected_slot`, or `BlockId::AIR` whenever that slot is empty (`None`).
    #[cfg_attr(not(test), allow(dead_code))]
    #[inline]
    pub fn selected_block(&self, selected_slot: usize) -> BlockId {
        self.selected_stack(selected_slot)
            .map(|s| s.item)
            .unwrap_or(BlockId::AIR)
    }

    #[cfg_attr(not(test), allow(dead_code))]
    #[inline]
    pub fn effective_held_block(&self, selected_slot: usize) -> BlockId {
        self.selected_block(selected_slot)
    }

    /// Assigns 1 item into `slot` (or clears to `None` if `block.is_air()`).
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn assign_slot(&mut self, slot: usize, block: BlockId) {
        if slot < HOTBAR_SIZE {
            self.hotbar[slot] = ItemStack::sanitized(block, 1);
        }
    }

    pub fn filtered_items(&self) -> Vec<BlockId> {
        let raw = self.search.trim().to_lowercase();
        let num_query = raw.strip_prefix('#').unwrap_or(&raw);
        inventory_catalog()
            .iter()
            .copied()
            .filter(|&block| {
                if !block_matches_category(block, self.category) {
                    return false;
                }
                if raw.is_empty() {
                    return true;
                }
                let def = block.def();
                def.display_name.to_lowercase().contains(&raw)
                    || def.string_id.to_lowercase().contains(&raw)
                    || def.key.to_lowercase().contains(&raw)
                    || block.numeric_id().to_string() == num_query
                    || block_category(block).label().to_lowercase().contains(&raw)
            })
            .collect()
    }
}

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

/// Renders Tessera's slot-based Inventory (`3×9` backpack + `1×9` hotbar) and, in Freeplay mode,
/// the side-by-side searchable `Creativo` catalog panel with Trash slot & full numeric/string ID tooltips.
pub fn draw_inventory_overlay(
    ctx: &egui::Context,
    inventory: &mut InventoryState,
    selected_slot: usize,
    icon_cache: &mut BlockIconCache,
) -> Vec<InventoryAction> {
    let mut actions = Vec::new();
    let active_slot = selected_slot.min(HOTBAR_SIZE - 1);
    let screen = ctx.screen_rect();
    let show_creative = !inventory.is_story_mode;

    // Subtle atmospheric radial vignette behind modal panels
    let bg_painter = ctx.layer_painter(egui::LayerId::new(
        egui::Order::Middle,
        egui::Id::new("inventory_vignette_backdrop"),
    ));
    ui_theme::paint_radial_vignette(&bg_painter, screen, 128);

    let shift_held = ctx.input(|i| i.modifiers.shift);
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

    const COLS: usize = HOTBAR_SIZE;
    const SLOT_SIZE: f32 = 44.0;
    const SLOT_GAP: f32 = 5.0;
    const ICON_PX: f32 = 34.0;
    const GRID_W: f32 = (COLS as f32) * SLOT_SIZE + ((COLS - 1) as f32) * SLOT_GAP;

    let mut hovered_info: Option<(BlockId, Option<u32>)> = None;
    let mut player_panel_rect = egui::Rect::NOTHING;
    let mut creative_panel_rect = egui::Rect::NOTHING;

    let total_width_half = if show_creative { GRID_W + 32.0 } else { 0.0 };
    let inv_offset_x = if show_creative {
        -(total_width_half * 0.5 + 10.0)
    } else {
        0.0
    };

    // ------------------------------------------------------------------------
    // PANEL 1: PLAYER INVENTARIO (3×9 Backpack + 1×9 Hotbar)
    // ------------------------------------------------------------------------
    egui::Area::new(egui::Id::new("tessera_inventory_modal"))
        .order(egui::Order::Foreground)
        .movable(false)
        .anchor(egui::Align2::CENTER_CENTER, egui::vec2(inv_offset_x, 0.0))
        .show(ctx, |ui| {
            let modal_bg_slot = ui.painter().add(egui::Shape::Noop);
            let modal_resp = egui::Frame::NONE
                .inner_margin(egui::Margin::symmetric(16, 14))
                .show(ui, |ui| {
                    ui.vertical(|ui| {
                        ui.set_width(GRID_W);
                        ui.spacing_mut().item_spacing.y = 8.0;

                        // Header bar
                        ui.horizontal(|ui| {
                            ui.set_width(GRID_W);
                            ui.label(
                                egui::RichText::new("Inventario")
                                    .font(ui_theme::font_semibold(16.0))
                                    .color(ui_theme::HUESO),
                            );
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    let mode_text = if inventory.is_story_mode {
                                        "Historia"
                                    } else {
                                        "Modo Libre"
                                    };
                                    let mode_col = if inventory.is_story_mode {
                                        ui_theme::BRONCE
                                    } else {
                                        ui_theme::PATINA
                                    };
                                    ui.label(
                                        egui::RichText::new(mode_text)
                                            .font(ui_theme::font_mono(10.5))
                                            .color(mode_col),
                                    );
                                },
                            );
                        });

                        // Subtle divider
                        let (h_rule, _) =
                            ui.allocate_exact_size(egui::vec2(GRID_W, 1.0), egui::Sense::hover());
                        ui.painter().line_segment(
                            [h_rule.left_center(), h_rule.right_center()],
                            egui::Stroke::new(
                                1.0_f32,
                                egui::Color32::from_rgba_unmultiplied(241, 233, 214, 24),
                            ),
                        );

                        // 3 × 9 Backpack grid
                        ui.vertical(|ui| {
                            ui.spacing_mut().item_spacing.y = SLOT_GAP;
                            for row in 0..3 {
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = SLOT_GAP;
                                    for col in 0..COLS {
                                        let slot_idx = row * COLS + col;
                                        let target = SlotTarget::Backpack(slot_idx);
                                        if let Some(info) = draw_storage_slot(
                                            ui,
                                            inventory,
                                            icon_cache,
                                            target,
                                            SLOT_SIZE,
                                            ICON_PX,
                                            false,
                                            None,
                                            shift_held,
                                            pressed_hotbar_digit,
                                            &mut actions,
                                        ) {
                                            hovered_info = Some(info);
                                        }
                                    }
                                });
                            }
                        });

                        // Separator between backpack & 1..9 hotbar
                        let (rule_rect, _) =
                            ui.allocate_exact_size(egui::vec2(GRID_W, 2.0), egui::Sense::hover());
                        ui.painter().line_segment(
                            [rule_rect.left_center(), rule_rect.right_center()],
                            egui::Stroke::new(
                                1.0_f32,
                                ui_theme::with_alpha(ui_theme::PATINA, 72),
                            ),
                        );

                        // 1 × 9 Hotbar row
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = SLOT_GAP;
                            for col in 0..HOTBAR_SIZE {
                                let target = SlotTarget::Hotbar(col);
                                if let Some(info) = draw_storage_slot(
                                    ui,
                                    inventory,
                                    icon_cache,
                                    target,
                                    SLOT_SIZE,
                                    ICON_PX,
                                    col == active_slot,
                                    Some(col + 1),
                                    shift_held,
                                    pressed_hotbar_digit,
                                    &mut actions,
                                ) {
                                    hovered_info = Some(info);
                                }
                            }
                        });
                    });
                });

            player_panel_rect = modal_resp.response.rect;
            paint_obsidian_panel(ui.painter(), modal_bg_slot, player_panel_rect);
        });

    // ------------------------------------------------------------------------
    // PANEL 2: SIDE-BY-SIDE CREATIVO CATALOG (Only in Freeplay Mode)
    // ------------------------------------------------------------------------
    if show_creative {
        let filtered = inventory.filtered_items();
        let cre_offset_x = total_width_half * 0.5 + 10.0;
        let cre_grid_w = GRID_W + 10.0;

        egui::Area::new(egui::Id::new("tessera_creative_modal"))
            .order(egui::Order::Foreground)
            .movable(false)
            .anchor(egui::Align2::CENTER_CENTER, egui::vec2(cre_offset_x, 0.0))
            .show(ctx, |ui| {
                let cre_bg_slot = ui.painter().add(egui::Shape::Noop);
                let cre_resp = egui::Frame::NONE
                    .inner_margin(egui::Margin::symmetric(16, 14))
                    .show(ui, |ui| {
                        ui.vertical(|ui| {
                            ui.set_width(cre_grid_w);
                            ui.spacing_mut().item_spacing.y = 8.0;

                            // Title + Search Bar row
                            ui.horizontal(|ui| {
                                ui.set_width(cre_grid_w);
                                ui.label(
                                    egui::RichText::new("Creativo")
                                        .font(ui_theme::font_semibold(16.0))
                                        .color(ui_theme::HUESO),
                                );
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        draw_search_input(ui, inventory, 210.0);
                                    },
                                );
                            });

                            // Category pills
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 5.0;
                                for &cat in InventoryCategory::ALL {
                                    let active = inventory.category == cat;
                                    if minimal_filter_tab(ui, cat.label(), active).clicked() {
                                        inventory.category = cat;
                                    }
                                }
                            });

                            // Catalog scrollable grid (matches height cleanly alongside Inventory)
                            let grid_h = SLOT_SIZE * 4.0 + SLOT_GAP * 3.0 + 4.0;
                            egui::ScrollArea::vertical()
                                .id_salt("creative_catalog_scroll")
                                .max_height(grid_h)
                                .min_scrolled_height(grid_h)
                                .show(ui, |ui| {
                                    ui.set_width(cre_grid_w);
                                    ui.spacing_mut().item_spacing.y = SLOT_GAP;
                                    if filtered.is_empty() {
                                        ui.vertical_centered(|ui| {
                                            ui.add_space(64.0);
                                            ui.label(
                                                egui::RichText::new("Sin coincidencias")
                                                    .font(ui_theme::font_regular(12.5))
                                                    .color(ui_theme::HUESO_DIM),
                                            );
                                        });
                                    } else {
                                        for row in filtered.chunks(COLS) {
                                            ui.horizontal(|ui| {
                                                ui.spacing_mut().item_spacing.x = SLOT_GAP;
                                                for &block in row {
                                                    let (rect, resp) = ui.allocate_exact_size(
                                                        egui::vec2(SLOT_SIZE, SLOT_SIZE),
                                                        egui::Sense::click(),
                                                    );
                                                    let hovered = resp.hovered();
                                                    if hovered {
                                                        hovered_info = Some((block, None));
                                                        ui.ctx().set_cursor_icon(
                                                            egui::CursorIcon::PointingHand,
                                                        );
                                                    }
                                                    let fill = if hovered {
                                                        egui::Color32::from_rgba_unmultiplied(
                                                            255, 255, 255, 20,
                                                        )
                                                    } else {
                                                        ui_theme::with_alpha(
                                                            ui_theme::BASALTO_DEEP,
                                                            192,
                                                        )
                                                    };
                                                    let border = if hovered {
                                                        ui_theme::with_alpha(ui_theme::PATINA, 185)
                                                    } else {
                                                        egui::Color32::from_rgba_unmultiplied(
                                                            255, 255, 255, 18,
                                                        )
                                                    };
                                                    let p = ui.painter();
                                                    p.rect_filled(
                                                        rect,
                                                        egui::CornerRadius::same(5),
                                                        fill,
                                                    );
                                                    p.rect_stroke(
                                                        rect,
                                                        egui::CornerRadius::same(5),
                                                        egui::Stroke::new(1.0_f32, border),
                                                        egui::StrokeKind::Inside,
                                                    );

                                                    let icon_rect = egui::Rect::from_center_size(
                                                        rect.center(),
                                                        egui::vec2(ICON_PX, ICON_PX),
                                                    );
                                                    icon_cache.paint_icon(
                                                        ui,
                                                        icon_rect,
                                                        block,
                                                        egui::Color32::WHITE,
                                                    );

                                                    if resp.clicked() {
                                                        let grab_qty =
                                                            if shift_held { MAX_ITEM_STACK } else { 1 };
                                                        if let Some(cur) =
                                                            inventory.cursor_stack.as_mut()
                                                        {
                                                            if cur.item == block {
                                                                cur.count = (cur.count + grab_qty)
                                                                    .min(MAX_ITEM_STACK);
                                                            } else {
                                                                inventory.cursor_stack = Some(
                                                                    ItemStack {
                                                                        item: block,
                                                                        count: grab_qty,
                                                                    },
                                                                );
                                                            }
                                                        } else {
                                                            inventory.cursor_stack =
                                                                Some(ItemStack {
                                                                    item: block,
                                                                    count: grab_qty,
                                                                });
                                                        }
                                                    } else if resp.secondary_clicked() {
                                                        let cur = inventory.hotbar[active_slot];
                                                        let next = match cur {
                                                            Some(s) if s.item == block => {
                                                                ItemStack {
                                                                    item: block,
                                                                    count: (s.count + 1)
                                                                        .min(MAX_ITEM_STACK),
                                                                }
                                                            }
                                                            _ => ItemStack {
                                                                item: block,
                                                                count: 1,
                                                            },
                                                        };
                                                        inventory.set_slot_stack(
                                                            SlotTarget::Hotbar(active_slot),
                                                            Some(next),
                                                        );
                                                        actions.push(
                                                            InventoryAction::SetHotbarSlot {
                                                                slot: active_slot,
                                                                stack: Some(next),
                                                            },
                                                        );
                                                    } else if hovered {
                                                        if let Some(digit) = pressed_hotbar_digit {
                                                            let stack = ItemStack {
                                                                item: block,
                                                                count: 1,
                                                            };
                                                            inventory.set_slot_stack(
                                                                SlotTarget::Hotbar(digit),
                                                                Some(stack),
                                                            );
                                                            actions.push(
                                                                InventoryAction::SetHotbarSlot {
                                                                    slot: digit,
                                                                    stack: Some(stack),
                                                                },
                                                            );
                                                        }
                                                    }
                                                }
                                            });
                                        }
                                    }
                                });

                            // Bottom footer: hint + Trash/Clear button
                            ui.horizontal(|ui| {
                                ui.set_width(cre_grid_w);
                                ui.label(
                                    egui::RichText::new("Clic: tomar · Clic der.: ranura activa · 1-9: asignar")
                                        .font(ui_theme::font_regular(10.5))
                                        .color(ui_theme::HUESO_DIM),
                                );
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        let label = if inventory.cursor_stack.is_some() {
                                            "Descartar"
                                        } else {
                                            "Vaciar barra"
                                        };
                                        let btn = minimal_danger_tab(ui, label);
                                        if btn.clicked() {
                                            if inventory.cursor_stack.is_some() {
                                                inventory.cursor_stack = None;
                                            } else {
                                                for slot in 0..HOTBAR_SIZE {
                                                    inventory.set_slot_stack(
                                                        SlotTarget::Hotbar(slot),
                                                        None,
                                                    );
                                                    actions.push(
                                                        InventoryAction::SetHotbarSlot {
                                                            slot,
                                                            stack: None,
                                                        },
                                                    );
                                                }
                                            }
                                        }
                                    },
                                );
                            });
                        });
                    });

                creative_panel_rect = cre_resp.response.rect;
                paint_obsidian_panel(ui.painter(), cre_bg_slot, creative_panel_rect);
            });
    }

    // Drop held cursor item into world when clicking outside all inventory panels
    let primary_click_outside = ctx.input(|i| {
        i.pointer.primary_clicked()
            && i.pointer.interact_pos().is_some_and(|pt| {
                !player_panel_rect.contains(pt)
                    && (!show_creative || !creative_panel_rect.contains(pt))
            })
    });
    if primary_click_outside {
        if let Some(held) = inventory.cursor_stack.take() {
            actions.push(InventoryAction::DropStack(held));
        }
    }

    // ------------------------------------------------------------------------
    // FLOATING CURSOR STACK ICON (when moving stacks between slots)
    // ------------------------------------------------------------------------
    if let Some(cursor) = inventory.cursor_stack {
        if let Some(pt) = ctx.input(|i| i.pointer.hover_pos()) {
            let p = ctx.layer_painter(egui::LayerId::new(
                egui::Order::Tooltip,
                egui::Id::new("inventory_cursor_stack"),
            ));
            let rect = egui::Rect::from_center_size(pt, egui::vec2(38.0, 38.0));
            let tex_id = icon_cache.icon_for(ctx, cursor.item);
            p.image(
                tex_id,
                rect,
                egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                egui::Color32::WHITE,
            );
            if cursor.count > 1 {
                paint_stack_count(&p, rect.expand(3.0), cursor.count);
            }
        }
    }

    // ------------------------------------------------------------------------
    // HOVER TOOLTIP WITH DISPLAY NAME + NUMERIC ID (#N) + STRING ID (tessera:...)
    // ------------------------------------------------------------------------
    if inventory.cursor_stack.is_none() {
        if let Some((block, stack_count)) = hovered_info {
            if let Some(pt) = ctx.input(|i| i.pointer.hover_pos()) {
                paint_item_id_tooltip(ctx, pt, screen, block, stack_count);
            }
        }
    }

    actions
}

#[allow(clippy::too_many_arguments)]
fn draw_storage_slot(
    ui: &mut egui::Ui,
    inventory: &mut InventoryState,
    icon_cache: &mut BlockIconCache,
    target: SlotTarget,
    slot_size: f32,
    icon_px: f32,
    is_active_hotbar: bool,
    hotbar_digit: Option<usize>,
    shift_held: bool,
    pressed_hotbar_digit: Option<usize>,
    actions: &mut Vec<InventoryAction>,
) -> Option<(BlockId, Option<u32>)> {
    let stack = inventory.slot_stack(target);
    let (rect, resp) =
        ui.allocate_exact_size(egui::vec2(slot_size, slot_size), egui::Sense::click());
    let hovered = resp.hovered();
    if hovered && (stack.is_some() || inventory.cursor_stack.is_some()) {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }

    let p = ui.painter();
    let fill = if hovered {
        egui::Color32::from_rgba_unmultiplied(255, 255, 255, 20)
    } else if is_active_hotbar {
        ui_theme::with_alpha(ui_theme::PIZARRA, 224)
    } else {
        ui_theme::with_alpha(ui_theme::BASALTO_DEEP, 196)
    };
    let border = if is_active_hotbar {
        ui_theme::PATINA
    } else if hovered {
        ui_theme::with_alpha(ui_theme::HUESO, 130)
    } else {
        egui::Color32::from_rgba_unmultiplied(255, 255, 255, 18)
    };

    p.rect_filled(rect, egui::CornerRadius::same(5), fill);
    p.rect_stroke(
        rect,
        egui::CornerRadius::same(5),
        egui::Stroke::new(if is_active_hotbar { 1.4_f32 } else { 1.0_f32 }, border),
        egui::StrokeKind::Inside,
    );

    if let Some(st) = stack {
        let icon_rect = egui::Rect::from_center_size(
            rect.center(),
            egui::vec2(icon_px, icon_px),
        );
        icon_cache.paint_icon(ui, icon_rect, st.item, egui::Color32::WHITE);
        if inventory.is_story_mode || st.count > 1 {
            paint_stack_count(p, rect, st.count);
        }
    }

    if let Some(digit) = hotbar_digit {
        p.text(
            rect.left_top() + egui::vec2(4.0, 2.5),
            egui::Align2::LEFT_TOP,
            format!("{digit}"),
            ui_theme::font_mono(9.0),
            if is_active_hotbar {
                ui_theme::PATINA
            } else {
                ui_theme::with_alpha(ui_theme::HUESO_DIM, 145)
            },
        );
    }

    // Slot interaction
    if resp.clicked() {
        if shift_held && inventory.cursor_stack.is_none() && stack.is_some() {
            actions.push(InventoryAction::QuickMove(target));
        } else {
            handle_left_slot_click(inventory, target, actions);
        }
    } else if resp.secondary_clicked() {
        handle_right_slot_click(inventory, target, actions);
    } else if hovered {
        if let Some(digit) = pressed_hotbar_digit {
            let hb_target = SlotTarget::Hotbar(digit);
            if hb_target != target {
                let src = inventory.slot_stack(target);
                let dst = inventory.slot_stack(hb_target);
                inventory.set_slot_stack(target, dst);
                inventory.set_slot_stack(hb_target, src);
                emit_slot_action(target, dst, actions);
                emit_slot_action(hb_target, src, actions);
            }
        }
    }

    if hovered {
        stack.map(|s| (s.item, Some(s.count)))
    } else {
        None
    }
}

fn emit_slot_action(
    target: SlotTarget,
    stack: Option<ItemStack>,
    actions: &mut Vec<InventoryAction>,
) {
    match target {
        SlotTarget::Hotbar(slot) => actions.push(InventoryAction::SetHotbarSlot { slot, stack }),
        SlotTarget::Backpack(slot) => {
            actions.push(InventoryAction::SetBackpackSlot { slot, stack })
        }
    }
}

fn handle_left_slot_click(
    inventory: &mut InventoryState,
    target: SlotTarget,
    actions: &mut Vec<InventoryAction>,
) {
    let slot_cur = inventory.slot_stack(target);
    match (inventory.cursor_stack.take(), slot_cur) {
        (None, Some(s)) => {
            inventory.cursor_stack = Some(s);
            inventory.set_slot_stack(target, None);
            emit_slot_action(target, None, actions);
        }
        (Some(held), None) => {
            inventory.set_slot_stack(target, Some(held));
            emit_slot_action(target, Some(held), actions);
        }
        (Some(mut held), Some(mut dst)) => {
            if held.item == dst.item && dst.count < MAX_ITEM_STACK {
                let space = MAX_ITEM_STACK - dst.count;
                let move_n = space.min(held.count);
                dst.count += move_n;
                held.count -= move_n;
                inventory.set_slot_stack(target, Some(dst));
                emit_slot_action(target, Some(dst), actions);
                if held.count > 0 {
                    inventory.cursor_stack = Some(held);
                }
            } else {
                inventory.set_slot_stack(target, Some(held));
                emit_slot_action(target, Some(held), actions);
                inventory.cursor_stack = Some(dst);
            }
        }
        (None, None) => {}
    }
}

fn handle_right_slot_click(
    inventory: &mut InventoryState,
    target: SlotTarget,
    actions: &mut Vec<InventoryAction>,
) {
    let slot_cur = inventory.slot_stack(target);
    match (inventory.cursor_stack, slot_cur) {
        (None, Some(s)) => {
            let take = s.count.div_ceil(2);
            let rem = s.count.saturating_sub(take);
            inventory.cursor_stack = ItemStack::sanitized(s.item, take);
            let next_slot = ItemStack::sanitized(s.item, rem);
            inventory.set_slot_stack(target, next_slot);
            emit_slot_action(target, next_slot, actions);
        }
        (Some(mut held), None) => {
            let placed = Some(ItemStack {
                item: held.item,
                count: 1,
            });
            held.count -= 1;
            inventory.cursor_stack = ItemStack::sanitized(held.item, held.count);
            inventory.set_slot_stack(target, placed);
            emit_slot_action(target, placed, actions);
        }
        (Some(mut held), Some(mut dst)) => {
            if held.item == dst.item && dst.count < MAX_ITEM_STACK {
                dst.count += 1;
                held.count -= 1;
                inventory.cursor_stack = ItemStack::sanitized(held.item, held.count);
                inventory.set_slot_stack(target, Some(dst));
                emit_slot_action(target, Some(dst), actions);
            }
        }
        (None, None) => {}
    }
}

fn draw_search_input(ui: &mut egui::Ui, inventory: &mut InventoryState, width: f32) {
    let search_bg_slot = ui.painter().add(egui::Shape::Noop);
    let search_resp = egui::Frame::NONE
        .inner_margin(egui::Margin::symmetric(8, 4))
        .show(ui, |ui| {
            ui.set_width(width - 16.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 5.0;
                let (mag_rect, _) =
                    ui.allocate_exact_size(egui::vec2(11.0, 12.0), egui::Sense::hover());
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
                let edit_w = if has_text { width - 56.0 } else { width - 40.0 };
                let edit = egui::TextEdit::singleline(&mut inventory.search)
                    .desired_width(edit_w)
                    .font(ui_theme::font_regular(12.0))
                    .text_color(ui_theme::HUESO)
                    .frame(false)
                    .hint_text("Buscar nombre, #id o tessera:...");
                let resp = ui.add(edit);
                inventory.search_focused = resp.has_focus();

                if has_text {
                    let (clr_rect, clr_resp) =
                        ui.allocate_exact_size(egui::vec2(12.0, 12.0), egui::Sense::click());
                    if clr_resp.hovered() {
                        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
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
}

fn paint_item_id_tooltip(
    ctx: &egui::Context,
    pointer: egui::Pos2,
    screen: egui::Rect,
    block: BlockId,
    count: Option<u32>,
) {
    let def = block.def();
    let title = def.display_name.to_string();
    let id_line = block.format_id_badge();
    let kind_line = if block.is_item_only() {
        format!("Artículo · {} · No colocable", def.material.label())
    } else if def.light_radius > 0.0 {
        format!("Luz {:.1} m · Dureza {:.2}s", def.light_radius, def.hardness_secs)
    } else {
        format!(
            "{} · {}",
            block_category(block).label(),
            count.map(|c| format!("Cantidad {c}/{MAX_ITEM_STACK}"))
                .unwrap_or_else(|| format!("Dureza {:.2}s", def.hardness_secs))
        )
    };
    let desc = block_description(block);

    let tip_w = 248.0_f32;
    let tip_h = 74.0_f32;
    let mut x = pointer.x + 14.0;
    let mut y = pointer.y + 14.0;
    if x + tip_w > screen.max.x - 10.0 {
        x = (pointer.x - tip_w - 10.0).max(screen.min.x + 10.0);
    }
    if y + tip_h > screen.max.y - 10.0 {
        y = (pointer.y - tip_h - 10.0).max(screen.min.y + 10.0);
    }
    let rect = egui::Rect::from_min_size(egui::pos2(x, y), egui::vec2(tip_w, tip_h));
    let p = ctx.layer_painter(egui::LayerId::new(
        egui::Order::Tooltip,
        egui::Id::new("tessera_item_tooltip"),
    ));
    p.rect_filled(
        rect,
        egui::CornerRadius::same(6),
        ui_theme::with_alpha(ui_theme::BASALTO_DEEP, 244),
    );
    p.rect_stroke(
        rect,
        egui::CornerRadius::same(6),
        egui::Stroke::new(1.1_f32, ui_theme::with_alpha(ui_theme::PATINA, 160)),
        egui::StrokeKind::Inside,
    );
    p.text(
        rect.min + egui::vec2(10.0, 8.0),
        egui::Align2::LEFT_TOP,
        title,
        ui_theme::font_semibold(13.0),
        ui_theme::HUESO,
    );
    p.text(
        rect.min + egui::vec2(10.0, 26.0),
        egui::Align2::LEFT_TOP,
        id_line,
        ui_theme::font_mono(10.5),
        ui_theme::PATINA,
    );
    p.text(
        rect.min + egui::vec2(10.0, 41.0),
        egui::Align2::LEFT_TOP,
        kind_line,
        ui_theme::font_regular(10.5),
        ui_theme::BRONCE,
    );
    let galley = p.layout(
        desc.to_string(),
        ui_theme::font_regular(10.0),
        ui_theme::HUESO_DIM,
        tip_w - 20.0,
    );
    p.galley(rect.min + egui::vec2(10.0, 56.0), galley, ui_theme::HUESO_DIM);
}

fn paint_obsidian_panel(painter: &egui::Painter, slot: egui::layers::ShapeIdx, rect: egui::Rect) {
    let radius = egui::CornerRadius::same(6);
    let mut shapes = Vec::with_capacity(5);
    for &(expand, alpha) in &[(8.0_f32, 16_u8), (3.0_f32, 36_u8)] {
        shapes.push(egui::Shape::rect_filled(
            rect.expand(expand).translate(egui::vec2(0.0, expand * 0.35)),
            egui::CornerRadius::same((6.0 + expand * 0.4).round() as u8),
            ui_theme::with_alpha(ui_theme::BASALTO_DEEP, alpha),
        ));
    }
    shapes.push(egui::Shape::rect_filled(
        rect,
        radius,
        ui_theme::with_alpha(ui_theme::BASALTO, 238),
    ));
    shapes.push(egui::Shape::line_segment(
        [
            egui::pos2(rect.min.x + 6.0, rect.min.y + 1.0),
            egui::pos2(rect.max.x - 6.0, rect.min.y + 1.0),
        ],
        egui::Stroke::new(1.0_f32, egui::Color32::from_rgba_unmultiplied(255, 255, 255, 16)),
    ));
    shapes.push(egui::Shape::rect_stroke(
        rect,
        radius,
        egui::Stroke::new(1.0_f32, egui::Color32::from_rgba_unmultiplied(255, 255, 255, 22)),
        egui::StrokeKind::Inside,
    ));
    painter.set(slot, egui::Shape::Vec(shapes));
}

fn minimal_filter_tab(ui: &mut egui::Ui, label: &str, active: bool) -> egui::Response {
    let font = if active {
        ui_theme::font_semibold(11.5)
    } else {
        ui_theme::font_regular(11.5)
    };
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_owned(), font.clone(), ui_theme::HUESO);
    let desired = egui::vec2((galley.size().x + 16.0).max(40.0), 24.0);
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
        p.text(rect.center(), egui::Align2::CENTER_CENTER, label, font, col);
    }
    resp
}

fn minimal_danger_tab(ui: &mut egui::Ui, label: &str) -> egui::Response {
    let font = ui_theme::font_semibold(10.5);
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_owned(), font.clone(), ui_theme::BRASA);
    let desired = egui::vec2(galley.size().x + 16.0, 22.0);
    let (rect, resp) = ui.allocate_exact_size(desired, egui::Sense::click());
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    let p = ui.painter();
    p.rect_filled(
        rect,
        egui::CornerRadius::same(5),
        ui_theme::with_alpha(ui_theme::BRASA, if resp.hovered() { 42 } else { 22 }),
    );
    p.rect_stroke(
        rect,
        egui::CornerRadius::same(5),
        egui::Stroke::new(1.0_f32, ui_theme::with_alpha(ui_theme::BRASA, 110)),
        egui::StrokeKind::Inside,
    );
    p.text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        label,
        font,
        ui_theme::BRASA,
    );
    resp
}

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

fn paint_search_icon(painter: &egui::Painter, center: egui::Pos2, color: egui::Color32) {
    let lens = center + egui::vec2(-1.2, -1.2);
    painter.circle_stroke(lens, 3.4, egui::Stroke::new(1.2_f32, color));
    painter.line_segment(
        [lens + egui::vec2(2.4, 2.4), lens + egui::vec2(5.0, 5.0)],
        egui::Stroke::new(1.3_f32, color),
    );
}

fn paint_clear_x(painter: &egui::Painter, center: egui::Pos2, color: egui::Color32) {
    let r = 3.0_f32;
    let stroke = egui::Stroke::new(1.3_f32, color);
    painter.line_segment([center + egui::vec2(-r, -r), center + egui::vec2(r, r)], stroke);
    painter.line_segment([center + egui::vec2(r, -r), center + egui::vec2(-r, r)], stroke);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_inventory_starts_empty_until_synced_or_assigned() {
        let mut inv = InventoryState::default();
        assert_eq!(inv.hotbar.len(), 9);
        assert_eq!(inv.backpack.len(), 27);
        assert!(inv.hotbar.iter().all(|s| s.is_none()));
        assert_eq!(inv.effective_held_block(0), BlockId::AIR);

        inv.assign_slot(4, BlockId::AMBER_LANTERN);
        assert_eq!(inv.selected_block(4), BlockId::AMBER_LANTERN);
        assert_eq!(inv.effective_held_block(4), BlockId::AMBER_LANTERN);

        inv.assign_slot(4, BlockId::AIR);
        assert_eq!(inv.effective_held_block(4), BlockId::AIR);
    }

    #[test]
    fn catalog_filtering_supports_name_numeric_id_and_string_id() {
        let mut inv = InventoryState::default();
        assert_eq!(inventory_catalog().len(), 19);
        assert!(inventory_catalog().contains(&BlockId::STICK));
        assert!(inventory_catalog().iter().all(|b| !b.is_micro_voxel()));
        assert_eq!(inv.filtered_items().len(), 19);

        inv.search = "tessera:stick".to_string();
        assert_eq!(inv.filtered_items(), vec![BlockId::STICK]);

        inv.search = "#24".to_string();
        assert_eq!(inv.filtered_items(), vec![BlockId::STICK]);

        inv.search = "24".to_string();
        assert_eq!(inv.filtered_items(), vec![BlockId::STICK]);
    }

    #[test]
    fn inventory_overlay_renders_story_and_freeplay_creative_panels() {
        let ctx = egui::Context::default();
        ui_theme::install_tessera_theme(&ctx);
        let mut inv = InventoryState::default();
        inv.is_story_mode = false;
        inv.assign_slot(0, BlockId::STICK);
        inv.open();
        let mut icon_cache = BlockIconCache::new();

        let input = || egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::pos2(0.0, 0.0),
                egui::vec2(1280.0, 720.0),
            )),
            ..Default::default()
        };
        let _ = ctx.run(input(), |ctx| {
            let actions = draw_inventory_overlay(ctx, &mut inv, 0, &mut icon_cache);
            assert!(actions.is_empty());
        });

        let mut inv_rect = egui::Rect::NOTHING;
        let mut cre_rect = egui::Rect::NOTHING;
        let out = ctx.run(input(), |ctx| {
            let _ = draw_inventory_overlay(ctx, &mut inv, 0, &mut icon_cache);
            inv_rect = ctx
                .memory(|m| m.area_rect(egui::Id::new("tessera_inventory_modal")))
                .unwrap_or(egui::Rect::NOTHING);
            cre_rect = ctx
                .memory(|m| m.area_rect(egui::Id::new("tessera_creative_modal")))
                .unwrap_or(egui::Rect::NOTHING);
        });
        assert!(!out.shapes.is_empty());
        assert!(inv_rect.width() > 400.0 && cre_rect.width() > 400.0);
        assert!(
            inv_rect.max.x < cre_rect.min.x,
            "Inventario ({inv_rect:?}) and Creativo ({cre_rect:?}) must appear cleanly side-by-side"
        );
    }
}
