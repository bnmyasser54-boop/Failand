//! Small, shared settings panels used by both visual themes.
//!
//! The original settings page is intentionally dense. These panels keep the
//! Windows integration preferences reachable without adding another navigation
//! rail tab or hiding their actions behind fallback behavior.

use tiny_skia::Pixmap;

use crate::runtime::{RuntimeContext, SettingsSection};
use crate::state::{is_english, prayer_display_name};
use crate::ui_renderer::{
    fill_circle, fill_round_rect, FontEngine, HitRect, UiAction, UiHitMap,
};

const ROW_H: f32 = 32.0;

fn rgba(rgb: (u8, u8, u8), alpha: u8) -> (u8, u8, u8, u8) {
    (rgb.0, rgb.1, rgb.2, alpha)
}

fn draw_switch(
    pixmap: &mut Pixmap,
    x: f32,
    y: f32,
    enabled: bool,
    palette: &crate::state::M3Palette,
) {
    let track = if enabled {
        palette.primary
    } else {
        palette.surface_highest
    };
    fill_round_rect(pixmap, x, y, 36.0, 20.0, 10.0, rgba(track, 255));
    let knob_x = if enabled { x + 25.0 } else { x + 11.0 };
    fill_circle(
        pixmap,
        knob_x,
        y + 10.0,
        7.0,
        rgba(if enabled { palette.on_primary } else { palette.on_surface_variant }, 255),
    );
}

fn row_background(
    pixmap: &mut Pixmap,
    palette: &crate::state::M3Palette,
    x: f32,
    y: f32,
    w: f32,
) {
    fill_round_rect(pixmap, x, y, w, ROW_H, 8.0, rgba(palette.surface, 245));
}

fn toggle_row(
    pixmap: &mut Pixmap,
    fonts: &mut FontEngine,
    ctx: &RuntimeContext,
    hitmap: &mut UiHitMap,
    x: f32,
    y: f32,
    w: f32,
    label: &str,
    enabled: bool,
    action: UiAction,
) {
    let palette = ctx.active_m3_palette();
    row_background(pixmap, &palette, x, y, w);
    fonts.draw_text_centered_y(
        pixmap,
        x + 10.0,
        y + ROW_H * 0.5,
        label,
        11.0,
        false,
        rgba(palette.on_surface, 255),
        Some((w - 58.0).max(40.0)),
    );
    draw_switch(pixmap, x + w - 46.0, y + 6.0, enabled, &palette);
    hitmap.push(HitRect::new(x, y, w, ROW_H), action);
}

fn button_row(
    pixmap: &mut Pixmap,
    fonts: &mut FontEngine,
    ctx: &RuntimeContext,
    hitmap: &mut UiHitMap,
    x: f32,
    y: f32,
    w: f32,
    label: &str,
    value: &str,
    action: UiAction,
) {
    let palette = ctx.active_m3_palette();
    row_background(pixmap, &palette, x, y, w);
    let button_w = (fonts.measure_width(value, 9.5, true) + 18.0).clamp(54.0, w * 0.42);
    let button = HitRect::new(x + w - button_w - 6.0, y + 5.0, button_w, 22.0);
    fonts.draw_text_centered_y(
        pixmap,
        x + 10.0,
        y + ROW_H * 0.5,
        label,
        11.0,
        false,
        rgba(palette.on_surface, 255),
        Some((w - button_w - 28.0).max(40.0)),
    );
    fill_round_rect(
        pixmap,
        button.x,
        button.y,
        button.w,
        button.h,
        7.0,
        rgba(palette.primary_container, 255),
    );
    fonts.draw_text_centered_y(
        pixmap,
        button.x + 6.0,
        button.y + button.h * 0.5,
        value,
        9.5,
        true,
        rgba(palette.on_primary_container, 255),
        Some(button.w - 12.0),
    );
    hitmap.push(button, action);
}

fn stepper_row(
    pixmap: &mut Pixmap,
    fonts: &mut FontEngine,
    ctx: &RuntimeContext,
    hitmap: &mut UiHitMap,
    x: f32,
    y: f32,
    w: f32,
    label: &str,
    value: &str,
    minus: UiAction,
    plus: UiAction,
) {
    let palette = ctx.active_m3_palette();
    row_background(pixmap, &palette, x, y, w);
    fonts.draw_text_centered_y(
        pixmap,
        x + 10.0,
        y + ROW_H * 0.5,
        label,
        11.0,
        false,
        rgba(palette.on_surface, 255),
        Some((w - 150.0).max(40.0)),
    );
    let minus_rect = HitRect::new(x + w - 116.0, y + 5.0, 26.0, 22.0);
    let plus_rect = HitRect::new(x + w - 34.0, y + 5.0, 26.0, 22.0);
    for (rect, text, action) in [
        (minus_rect, "-", minus),
        (plus_rect, "+", plus),
    ] {
        fill_round_rect(
            pixmap,
            rect.x,
            rect.y,
            rect.w,
            rect.h,
            7.0,
            rgba(palette.surface_high, 255),
        );
        fonts.draw_text_centered_y(
            pixmap,
            rect.x + 7.0,
            rect.y + rect.h * 0.5,
            text,
            12.0,
            true,
            rgba(palette.on_surface, 255),
            None,
        );
        hitmap.push(rect, action);
    }
    fonts.draw_text_centered_y(
        pixmap,
        x + w - 82.0,
        y + ROW_H * 0.5,
        value,
        10.0,
        true,
        rgba(palette.on_surface_variant, 255),
        Some(34.0),
    );
}

fn note(
    pixmap: &mut Pixmap,
    fonts: &mut FontEngine,
    ctx: &RuntimeContext,
    x: f32,
    y: f32,
    w: f32,
    text: &str,
) {
    if text.is_empty() {
        return;
    }
    let palette = ctx.active_m3_palette();
    fonts.draw_text_centered_y(
        pixmap,
        x + 4.0,
        y + 10.0,
        text,
        9.5,
        false,
        rgba(palette.on_surface_variant, 245),
        Some((w - 8.0).max(40.0)),
    );
}

fn section_title(
    pixmap: &mut Pixmap,
    fonts: &mut FontEngine,
    ctx: &RuntimeContext,
    x: f32,
    y: f32,
    title: &str,
) {
    let palette = ctx.active_m3_palette();
    fonts.draw_text_centered_y(
        pixmap,
        x + 2.0,
        y + 10.0,
        title,
        13.0,
        true,
        rgba(palette.primary, 255),
        None,
    );
}

fn prayer_alert_row(
    pixmap: &mut Pixmap,
    fonts: &mut FontEngine,
    ctx: &RuntimeContext,
    hitmap: &mut UiHitMap,
    x: f32,
    y: f32,
    w: f32,
    index: usize,
    name: &str,
    enabled: bool,
    lead: u32,
) {
    let palette = ctx.active_m3_palette();
    row_background(pixmap, &palette, x, y, w);
    fonts.draw_text_centered_y(
        pixmap,
        x + 10.0,
        y + ROW_H * 0.5,
        name,
        11.0,
        false,
        rgba(palette.on_surface, 255),
        Some((w - 170.0).max(40.0)),
    );
    let switch_x = x + w - 151.0;
    draw_switch(pixmap, switch_x, y + 6.0, enabled, &palette);
    hitmap.push(
        HitRect::new(switch_x - 3.0, y + 3.0, 42.0, 26.0),
        UiAction::SettingPrayerAlertToggle(index),
    );
    let minus = HitRect::new(x + w - 103.0, y + 5.0, 26.0, 22.0);
    let plus = HitRect::new(x + w - 34.0, y + 5.0, 26.0, 22.0);
    for (rect, text, action) in [
        (minus, "-", UiAction::SettingPrayerAlertLead(index, -1)),
        (plus, "+", UiAction::SettingPrayerAlertLead(index, 1)),
    ] {
        fill_round_rect(
            pixmap,
            rect.x,
            rect.y,
            rect.w,
            rect.h,
            7.0,
            rgba(palette.surface_high, 255),
        );
        fonts.draw_text_centered_y(
            pixmap,
            rect.x + 7.0,
            rect.y + rect.h * 0.5,
            text,
            12.0,
            true,
            rgba(palette.on_surface, 255),
            None,
        );
        hitmap.push(rect, action);
    }
    fonts.draw_text_centered_y(
        pixmap,
        x + w - 70.0,
        y + ROW_H * 0.5,
        &format!("{lead}m"),
        10.0,
        true,
        rgba(palette.on_surface_variant, 255),
        Some(30.0),
    );
}

fn shortcut_row(
    pixmap: &mut Pixmap,
    fonts: &mut FontEngine,
    ctx: &RuntimeContext,
    hitmap: &mut UiHitMap,
    x: f32,
    y: f32,
    w: f32,
    index: usize,
    label: &str,
    combo: &str,
    enabled: bool,
) {
    let palette = ctx.active_m3_palette();
    row_background(pixmap, &palette, x, y, w);
    fonts.draw_text_centered_y(
        pixmap,
        x + 10.0,
        y + ROW_H * 0.5,
        label,
        10.5,
        false,
        rgba(palette.on_surface, 255),
        Some((w - 225.0).max(40.0)),
    );
    let switch_x = x + w - 194.0;
    draw_switch(pixmap, switch_x, y + 6.0, enabled, &palette);
    hitmap.push(
        HitRect::new(switch_x - 3.0, y + 3.0, 42.0, 26.0),
        UiAction::SettingToggleShortcut(index),
    );
    let edit = HitRect::new(x + w - 148.0, y + 5.0, 142.0, 22.0);
    fill_round_rect(
        pixmap,
        edit.x,
        edit.y,
        edit.w,
        edit.h,
        7.0,
        rgba(palette.primary_container, 255),
    );
    fonts.draw_text_centered_y(
        pixmap,
        edit.x + 6.0,
        edit.y + edit.h * 0.5,
        combo,
        9.0,
        true,
        rgba(palette.on_primary_container, 255),
        Some(edit.w - 12.0),
    );
    hitmap.push(edit, UiAction::SettingCycleShortcut(index));
}

fn island_row(
    pixmap: &mut Pixmap,
    fonts: &mut FontEngine,
    ctx: &RuntimeContext,
    hitmap: &mut UiHitMap,
    x: f32,
    y: f32,
    w: f32,
    index: usize,
    label: &str,
    enabled: bool,
) {
    let palette = ctx.active_m3_palette();
    row_background(pixmap, &palette, x, y, w);
    fonts.draw_text_centered_y(
        pixmap,
        x + 10.0,
        y + ROW_H * 0.5,
        label,
        11.0,
        false,
        rgba(palette.on_surface, 255),
        Some((w - 150.0).max(40.0)),
    );
    let switch_x = x + w - 151.0;
    draw_switch(pixmap, switch_x, y + 6.0, enabled, &palette);
    hitmap.push(
        HitRect::new(switch_x - 3.0, y + 3.0, 42.0, 26.0),
        UiAction::SettingToggleIslandElement(index),
    );
    let up = HitRect::new(x + w - 103.0, y + 5.0, 26.0, 22.0);
    let down = HitRect::new(x + w - 34.0, y + 5.0, 26.0, 22.0);
    for (rect, text, action) in [
        (up, "↑", UiAction::SettingMoveIslandElement(index, -1)),
        (down, "↓", UiAction::SettingMoveIslandElement(index, 1)),
    ] {
        fill_round_rect(
            pixmap,
            rect.x,
            rect.y,
            rect.w,
            rect.h,
            7.0,
            rgba(palette.surface_high, 255),
        );
        fonts.draw_text_centered_y(
            pixmap,
            rect.x + 7.0,
            rect.y + rect.h * 0.5,
            text,
            11.0,
            true,
            rgba(palette.on_surface, 255),
            None,
        );
        hitmap.push(rect, action);
    }
}

/// Draws the section switcher in the settings header. It returns nothing so
/// callers can keep their existing header layout unchanged.
pub(crate) fn draw_nav(
    pixmap: &mut Pixmap,
    fonts: &mut FontEngine,
    ctx: &RuntimeContext,
    hitmap: &mut UiHitMap,
    x: f32,
    center_y: f32,
    w: f32,
) {
    let palette = ctx.active_m3_palette();
    let sections = [
        (SettingsSection::General, "General"),
        (SettingsSection::Prayer, "Prayer"),
        (SettingsSection::Aeri, "Aeri"),
        (SettingsSection::Shortcuts, "Keys"),
        (SettingsSection::Island, "Island"),
    ];
    let total_w = w.min(430.0);
    let button_w = total_w / sections.len() as f32;
    let start_x = x + w - total_w;
    for (index, (section, label)) in sections.into_iter().enumerate() {
        let selected = ctx.settings_section == section;
        let rect = HitRect::new(
            start_x + index as f32 * button_w + 2.0,
            center_y - 8.0,
            (button_w - 4.0).max(20.0),
            16.0,
        );
        fill_round_rect(
            pixmap,
            rect.x,
            rect.y,
            rect.w,
            rect.h,
            8.0,
            rgba(
                if selected {
                    palette.primary_container
                } else {
                    palette.surface_high
                },
                255,
            ),
        );
        fonts.draw_text_centered_y(
            pixmap,
            rect.x + 5.0,
            center_y,
            label,
            8.8,
            selected,
            rgba(
                if selected {
                    palette.on_primary_container
                } else {
                    palette.on_surface_variant
                },
                255,
            ),
            Some((rect.w - 10.0).max(10.0)),
        );
        hitmap.push(rect, UiAction::SettingSection(section));
    }
}

/// Draws the non-General settings section. General remains the original page.
pub(crate) fn draw_panel(
    pixmap: &mut Pixmap,
    fonts: &mut FontEngine,
    ctx: &RuntimeContext,
    hitmap: &mut UiHitMap,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
) {
    let en = is_english(&ctx.app_state.language);
    let palette = ctx.active_m3_palette();
    fill_round_rect(pixmap, x, y, w, h, 14.0, rgba(palette.surface_low, 255));
    let mut row_y = y + 30.0;
    macro_rules! row {
        ($label:expr, $value:expr, $action:expr, $row_y:expr) => {{
            button_row(
                pixmap, fonts, ctx, hitmap, x, $row_y, w, $label, $value, $action,
            );
            $row_y += ROW_H + 3.0;
        }};
    }

    match ctx.settings_section {
        SettingsSection::General => {}
        SettingsSection::Prayer => {
            section_title(pixmap, fonts, ctx, x, y, if en { "Prayer & alerts" } else { "Jadwal & pengingat" });
            toggle_row(pixmap, fonts, ctx, hitmap, x, row_y, w, if en { "Prayer times" } else { "Jadwal sholat" }, ctx.app_state.prayer_enabled, UiAction::SettingTogglePrayer);
            row_y += ROW_H + 3.0;
            toggle_row(pixmap, fonts, ctx, hitmap, x, row_y, w, if en { "Prayer alerts" } else { "Pengingat sholat" }, ctx.app_state.prayer_alerts_enabled, UiAction::SettingTogglePrayerAlerts);
            row_y += ROW_H + 3.0;
            toggle_row(pixmap, fonts, ctx, hitmap, x, row_y, w, if en { "Notifications" } else { "Notifikasi" }, ctx.app_state.notif_enabled, UiAction::SettingToggleNotif);
            row_y += ROW_H + 3.0;
            toggle_row(pixmap, fonts, ctx, hitmap, x, row_y, w, if en { "System event alerts" } else { "Notifikasi peristiwa sistem" }, ctx.app_state.system_event_notifs, UiAction::SettingToggleSystemEvents);
            row_y += ROW_H + 3.0;
            toggle_row(pixmap, fonts, ctx, hitmap, x, row_y, w, if en { "24-hour Cairo clock" } else { "Jam Cairo 24 jam" }, ctx.app_state.clock_24h, UiAction::SettingToggleClock24h);
            row_y += ROW_H + 8.0;
            section_title(pixmap, fonts, ctx, x, row_y - 10.0, if en { "Advance alerts" } else { "Pengingat awal" });
            row_y += 18.0;
            let settings = ctx.app_state.prayer_alert_settings.clone();
            for (index, setting) in settings.iter().enumerate() {
                prayer_alert_row(
                    pixmap,
                    fonts,
                    ctx,
                    hitmap,
                    x,
                    row_y,
                    w,
                    index,
                    prayer_display_name(&setting.name, en),
                    setting.enabled,
                    setting.lead_minutes,
                );
                row_y += ROW_H + 3.0;
            }
            note(pixmap, fonts, ctx, x, row_y + 2.0, w, &ctx.sound_status);
        }
        SettingsSection::Aeri => {
            section_title(pixmap, fonts, ctx, x, y, "Aeri & search");
            toggle_row(pixmap, fonts, ctx, hitmap, x, row_y, w, "Aeri WebSocket", ctx.app_state.aeri_enabled, UiAction::SettingToggleAeri);
            row_y += ROW_H + 3.0;
            row!("Protocol profile", &ctx.app_state.aeri_protocol_profile, UiAction::SettingCycleAeriProfile, row_y);
            row!("YouTube API search", if ctx.app_state.youtube_search_enabled { "Enabled" } else { "Disabled" }, UiAction::SettingToggleYoutube, row_y);
            let index_label = if ctx.app_state.aeri_downloads_index.is_empty() {
                "Choose JSON".to_string()
            } else {
                std::path::Path::new(&ctx.app_state.aeri_downloads_index)
                    .file_name()
                    .map(|name| name.to_string_lossy().to_string())
                    .unwrap_or_else(|| "Selected".to_string())
            };
            row!("Downloads index (read-only)", &index_label, UiAction::SettingPickAeriDownloads, row_y);
            row!("Open Aeri panel", ctx.aeri_connection.as_str(), UiAction::AeriOpen, row_y);
            row_y += 4.0;
            note(pixmap, fonts, ctx, x, row_y, w, &ctx.aeri_error);
            row_y += 24.0;
            note(pixmap, fonts, ctx, x, row_y, w, &ctx.aeri_notice);
            row_y += 24.0;
            note(pixmap, fonts, ctx, x, row_y, w, "Unknown versions keep advanced commands disabled. The index is never modified.");
        }
        SettingsSection::Shortcuts => {
            section_title(pixmap, fonts, ctx, x, y, if en { "Global shortcuts" } else { "Pintasan global" });
            let bindings = ctx.app_state.shortcuts.clone();
            for (index, binding) in bindings.iter().enumerate() {
                let label = binding
                    .action_enum()
                    .map(|action| action.label())
                    .unwrap_or(&binding.action);
                shortcut_row(
                    pixmap,
                    fonts,
                    ctx,
                    hitmap,
                    x,
                    row_y,
                    w,
                    index,
                    label,
                    &binding.combo,
                    binding.enabled,
                );
                row_y += ROW_H + 3.0;
            }
            row!("Reset defaults", "Restore", UiAction::SettingResetShortcuts, row_y);
            if let Some(index) = ctx.shortcut_edit_index {
                note(pixmap, fonts, ctx, x, row_y, w, &format!("Editing shortcut {}: {}", index + 1, ctx.shortcut_draft));
                row_y += 24.0;
            }
            for error in ctx.hotkey_errors.iter().take(2) {
                note(pixmap, fonts, ctx, x, row_y, w, error);
                row_y += 24.0;
            }
            note(pixmap, fonts, ctx, x, row_y, w, "Click a combo, type Ctrl+Shift+key, then press Enter.");
        }
        SettingsSection::Island => {
            section_title(pixmap, fonts, ctx, x, y, if en { "Island behavior" } else { "Perilaku island" });
            row!("Island style", &ctx.app_state.island_style.to_uppercase(), UiAction::SettingCycleIslandStyle, row_y);
            row!("Position", if ctx.app_state.island_position == "bottom" { "Bottom" } else { "Top" }, UiAction::SettingTogglePosition, row_y);
            row!("Animation", &ctx.app_state.anim_preset.to_uppercase(), UiAction::SettingCycleAnimPreset, row_y);
            toggle_row(pixmap, fonts, ctx, hitmap, x, row_y, w, "Hover expand", ctx.app_state.hover_expand, UiAction::SettingToggleHoverExpand);
            row_y += ROW_H + 3.0;
            toggle_row(pixmap, fonts, ctx, hitmap, x, row_y, w, "Hover shadow", ctx.app_state.hover_shadow_enabled, UiAction::SettingToggleHoverShadow);
            row_y += ROW_H + 3.0;
            toggle_row(pixmap, fonts, ctx, hitmap, x, row_y, w, "Idle eyes", ctx.app_state.idle_eyes_enabled, UiAction::SettingToggleIdleEyes);
            row_y += ROW_H + 3.0;
            toggle_row(pixmap, fonts, ctx, hitmap, x, row_y, w, "Shrink when maximized", ctx.app_state.shrink_on_maximize, UiAction::SettingToggleShrinkOnMaximize);
            row_y += ROW_H + 3.0;
            stepper_row(pixmap, fonts, ctx, hitmap, x, row_y, w, "Compact width", &format!("{} px", ctx.app_state.compact_width), UiAction::SettingCompactWidth(-10), UiAction::SettingCompactWidth(10));
            row_y += ROW_H + 3.0;
            stepper_row(pixmap, fonts, ctx, hitmap, x, row_y, w, "Vertical offset", &format!("{} px", ctx.app_state.y_offset), UiAction::SettingYOffset(-5), UiAction::SettingYOffset(5));
            row_y += ROW_H + 8.0;
            section_title(pixmap, fonts, ctx, x, row_y - 10.0, "Island elements");
            row_y += 18.0;
            let elements = ctx.app_state.island_elements.clone();
            for (index, element) in elements.iter().enumerate() {
                if !matches!(element.id.as_str(), "media" | "notifications" | "focus" | "todo" | "shelf" | "prayer") {
                    continue;
                }
                island_row(pixmap, fonts, ctx, hitmap, x, row_y, w, index, &element.id, element.enabled);
                row_y += ROW_H + 3.0;
            }
        }
    }
}
