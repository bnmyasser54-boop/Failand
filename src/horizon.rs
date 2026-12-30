//! Failand Horizon tab — the flagship "living edge" page.
//!
//! Three interactive mechanics that do not exist in stock Failand:
//! 1. **Living sky card** — a procedurally painted dawn/dusk/night gradient with
//!    stars, sun/moon arc, drifting clouds and rolling hills (see `sky.rs`).
//! 2. **Horizon gesture sliders** — two wide "horizon" bars that map a finger /
//!    pointer position to a signed -1.0..=+1.0 normalized value. Dragging right
//!    sends the normalized value to the system volume or brightness, with a
//!    sticky dead zone at the centre so "neutral" is easy to hit.
//! 3. **Daily Pulse** — a circadian ring that blends weather quality, day length
//!    and moon phase with sunrise/sunset times and a todo streak chip.

use chrono::{Datelike, Timelike};
use tiny_skia::{
    Color, FillRule, LineCap, LineJoin, Paint, PathBuilder, Pixmap, Stroke, Transform,
};

use crate::dawn::{
    build_daily_pulse, horizon_offset_to_value, sky_palette_for_time, sky_phase_label,
    sun_elevation_factor, sun_times_minutes, weather_quality_score,
};
use crate::runtime::{ActiveTab, RuntimeContext};
use crate::sky::{draw_sky_glyph, paint_sky};
use crate::state::is_english;
use crate::ui_renderer::{
    alpha_scale, fill_circle, fill_round_rect, rounded_rect_path, stroke_circle,
    FontEngine, HitRect, UiAction, UiHitMap,
};

const PAGE_RADIUS: f32 = 20.0;

fn m3_glass_alpha(ctx: &RuntimeContext) -> bool {
    ctx.app_state.resolved_theme() == crate::state::UiTheme::Material3Glass
}

/// Rounded-rect mask covering the page surface `(x, y, w, h)`.
fn page_mask(pw: u32, ph: u32, x: f32, y: f32, w: f32, h: f32, r: f32) -> Option<tiny_skia::Mask> {
    let mut scratch = Pixmap::new(pw, ph)?;
    let path = rounded_rect_path(x, y, w, h, r)?;
    let mut paint = Paint::default();
    paint.set_color(Color::from_rgba8(255, 255, 255, 255));
    paint.anti_alias = true;
    scratch.fill_path(&path, &paint, FillRule::Winding, Transform::identity(), None);
    Some(tiny_skia::Mask::from_pixmap(
        scratch.as_ref(),
        tiny_skia::MaskType::Alpha,
    ))
}

/// Paints the Failand sky shader across the whole horizon card, clipped to the
/// card's rounded silhouette. Used both as the hero background and by tests.
#[allow(clippy::too_many_arguments)]
pub fn paint_horizon_backdrop(
    pixmap: &mut Pixmap,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    r: f32,
    hour: f64,
    phase: f32,
    op: f32,
    tilt: f32,
) {
    if w <= 2.0 || h <= 2.0 {
        return;
    }
    let pw = pixmap.width();
    let ph = pixmap.height();
    let Some(mask) = page_mask(pw, ph, x, y, w, h, r) else {
        return;
    };
    let pal = sky_palette_for_time(hour);
    paint_sky(pixmap, &mask, x, y, w, h, &pal, hour, phase, op, false, tilt);
}

#[allow(clippy::too_many_arguments)]
fn draw_arc(
    pixmap: &mut Pixmap,
    cx: f32,
    cy: f32,
    r: f32,
    start_deg: f32,
    sweep_deg: f32,
    width: f32,
    rgba: (u8, u8, u8, u8),
) {
    if rgba.3 == 0 || r <= 1.0 || sweep_deg.abs() < 0.5 {
        return;
    }
    let segs = ((sweep_deg.abs() / 6.0).ceil() as usize).max(2);
    let mut pb = PathBuilder::new();
    for i in 0..=segs {
        let t = i as f32 / segs as f32;
        let ang = (start_deg + sweep_deg * t).to_radians();
        let px = cx + ang.cos() * r;
        let py = cy + ang.sin() * r;
        if i == 0 {
            pb.move_to(px, py);
        } else {
            pb.line_to(px, py);
        }
    }
    if let Some(path) = pb.finish() {
        let mut paint = Paint::default();
        paint.set_color(Color::from_rgba8(rgba.0, rgba.1, rgba.2, rgba.3));
        paint.anti_alias = true;
        let stroke = Stroke {
            width,
            line_cap: LineCap::Round,
            line_join: LineJoin::Round,
            ..Stroke::default()
        };
        pixmap.stroke_path(&path, &paint, &stroke, Transform::identity(), None);
    }
}

/// A wide "horizon" touch bar: soft track, gradient-filled progress from the
/// left, rounded thumb and a live percentage. Returns nothing; the caller
/// registers the hit rect.
#[allow(clippy::too_many_arguments)]
fn draw_horizon_value_bar(
    pixmap: &mut Pixmap,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    percent: f32,
    accent: (u8, u8, u8),
    accent2: (u8, u8, u8),
    text_rgb: (u8, u8, u8),
    op: f32,
    active: bool,
) {
    let p = (percent / 100.0).clamp(0.0, 1.0);
    // Track
    fill_round_rect(
        pixmap,
        x,
        y,
        w,
        h,
        h * 0.5,
        alpha_scale((text_rgb.0, text_rgb.1, text_rgb.2, 54), op),
    );
    // Filled portion with a two-tone blend (accent -> accent2)
    let fill_w = (w * p).max(h * 0.9);
    if p > 0.001 {
        fill_round_rect(
            pixmap,
            x,
            y,
            fill_w.min(w),
            h,
            h * 0.5,
            alpha_scale((accent.0, accent.1, accent.2, 235), op),
        );
        let glow_w = (fill_w * 0.55).min(w);
        fill_round_rect(
            pixmap,
            x,
            y,
            glow_w,
            h,
            h * 0.5,
            alpha_scale((accent2.0, accent2.1, accent2.2, 180), op),
        );
    }
    // Thumb
    let thumb_x = (x + w * p).clamp(x + h * 0.5, x + w - h * 0.5);
    let thumb_r = if active { h * 0.62 + 1.0 } else { h * 0.52 };
    fill_circle(
        pixmap,
        thumb_x,
        y + h * 0.5,
        thumb_r,
        alpha_scale((255, 255, 255, 250), op),
    );
    fill_circle(
        pixmap,
        thumb_x,
        y + h * 0.5,
        (thumb_r * 0.46).max(1.1),
        alpha_scale((accent.0, accent.1, accent.2, 255), op),
    );
}

#[allow(clippy::too_many_arguments)]
pub fn draw_page_horizon(
    pixmap: &mut Pixmap,
    fonts: &mut FontEngine,
    ctx: &RuntimeContext,
    hitmap: &mut UiHitMap,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    op: f32,
) {
    let en = is_english(&ctx.app_state.language);
    let m3 = ctx.active_m3_palette();
    let glass = m3_glass_alpha(ctx);

    let now = chrono::Local::now();
    let hour = now.hour() as f64 + now.minute() as f64 / 60.0;
    let pal = sky_palette_for_time(hour);
    let phase = ctx.wave_phase as f32;

    // 1. Base card surface so text always has contrast even if the sky no-ops.
    fill_round_rect(
        pixmap,
        x,
        y,
        w,
        h,
        PAGE_RADIUS,
        alpha_scale(
            (
                m3.surface_low.0,
                m3.surface_low.1,
                m3.surface_low.2,
                if glass { 118 } else { 255 },
            ),
            op,
        ),
    );

    // 2. Living sky backdrop (clipped to the card silhouette). The sky layer is
    //    tilted by the pointer's horizontal position so the whole "horizon"
    //    responds to the cursor — the Failand signature interaction.
    let tilt = if ctx.app_state.horizon_gesture {
        horizon_offset_to_value(ctx.hover_x - (x + w * 0.5), w * 0.5, 0.35)
    } else {
        0.0
    };
    paint_horizon_backdrop(pixmap, x, y, w, h, PAGE_RADIUS, hour, phase, op, tilt);

    let px = x + 15.0;
    let py = y + 10.0;
    let pw = (w - 30.0).max(100.0);
    let text_main = (252u8, 252u8, 255u8);
    let text_dim = (222u8, 228u8, 244u8);

    // 3. Header: sky glyph + phase, right-aligned clock + date
    draw_sky_glyph(
        pixmap,
        px + 9.0 + tilt * 2.0,
        py + 7.0,
        16.0,
        &pal,
        op,
    );
    fonts.draw_text_centered_y(
        pixmap,
        px + 23.0,
        py + 7.0,
        sky_phase_label(hour, en),
        10.4,
        true,
        alpha_scale((text_dim.0, text_dim.1, text_dim.2, 245), op),
        None,
    );
    let cw_clock = fonts.measure_width(&ctx.clock_str, 15.0, true);
    fonts.draw_text_centered_y(
        pixmap,
        px + pw - cw_clock,
        py + 3.0,
        &ctx.clock_str,
        15.0,
        true,
        alpha_scale((text_main.0, text_main.1, text_main.2, 255), op),
        None,
    );
    let date_txt = now.format("%a, %d %b").to_string();
    let cw_date = fonts.measure_width(&date_txt, 9.4, false);
    fonts.draw_text_centered_y(
        pixmap,
        px + pw - cw_date,
        py + 18.0,
        &date_txt,
        9.4,
        false,
        alpha_scale((text_dim.0, text_dim.1, text_dim.2, 225), op),
        None,
    );

    // 4. Day arc + sunrise/sunset + daily pulse ring
    let weather_score = if ctx.weather.fetched_ok {
        Some(weather_quality_score(
            ctx.weather.weather_code.max(0) as u32,
            ctx.weather.temp_c as f64,
        ))
    } else {
        None
    };
    let lat = ctx.app_state.prayer_lat.unwrap_or(-6.2088);
    let lon = ctx.app_state.prayer_lon.unwrap_or(106.8456);
    let tz = ctx.app_state.prayer_tz_offset.unwrap_or(7.0);
    let doy = now.ordinal() as i32;
    let (rise_min, set_min) = sun_times_minutes(doy, lat, lon, tz);
    let rise_str = crate::dawn::minutes_to_hhmm(rise_min);
    let set_str = crate::dawn::minutes_to_hhmm(set_min);
    let pulse = build_daily_pulse(
        weather_score,
        (set_min - rise_min).max(1.0),
        &rise_str,
        &set_str,
        en,
    );

    let arc_cx = px + 64.0 + tilt * 4.0;
    let arc_cy = py + 58.0;
    let arc_r = 32.0;
    draw_arc(
        pixmap,
        arc_cx,
        arc_cy,
        arc_r,
        180.0,
        180.0,
        2.0,
        alpha_scale((text_dim.0, text_dim.1, text_dim.2, 150), op),
    );
    let elev = sun_elevation_factor(hour, rise_min / 60.0, set_min / 60.0).clamp(-1.0, 1.0);
    let sun_ang = 180.0 + (elev * 0.5 + 0.5) * 180.0;
    let sun_x = arc_cx + sun_ang.to_radians().cos() * arc_r;
    let sun_y = arc_cy + sun_ang.to_radians().sin() * arc_r;
    fill_circle(
        pixmap,
        sun_x,
        sun_y,
        5.2,
        alpha_scale((pal.sun.0, pal.sun.1, pal.sun.2, 255), op),
    );
    fill_circle(
        pixmap,
        sun_x,
        sun_y,
        2.0,
        alpha_scale((255, 255, 255, 230), op),
    );
    let dw = fonts.measure_width(&rise_str, 10.4, true);
    fonts.draw_text_centered_y(
        pixmap,
        arc_cx - arc_r - dw * 0.62,
        arc_cy + 9.0,
        &rise_str,
        10.4,
        true,
        alpha_scale((text_main.0, text_main.1, text_main.2, 248), op),
        None,
    );
    let sw = fonts.measure_width(&set_str, 10.4, true);
    fonts.draw_text_centered_y(
        pixmap,
        arc_cx + arc_r - sw * 0.38,
        arc_cy + 9.0,
        &set_str,
        10.4,
        true,
        alpha_scale((text_main.0, text_main.1, text_main.2, 248), op),
        None,
    );

    // Daily Pulse ring (right side)
    let pulse_cx = x + w - 62.0;
    let pulse_cy = py + 50.0;
    let ring_r = 23.0;
    stroke_circle(
        pixmap,
        pulse_cx,
        pulse_cy,
        ring_r,
        5.0,
        alpha_scale((text_main.0, text_main.1, text_main.2, 46), op),
    );
    draw_arc(
        pixmap,
        pulse_cx,
        pulse_cy,
        ring_r,
        -90.0,
        (pulse.score as f32 / 100.0).clamp(0.0, 1.0) * 360.0,
        5.0,
        alpha_scale((pal.sun.0, pal.sun.1, pal.sun.2, 255), op),
    );
    let score_txt = format!("{}", pulse.score);
    let scw = fonts.measure_width(&score_txt, 15.0, true);
    fonts.draw_text_centered_y(
        pixmap,
        pulse_cx - scw * 0.5,
        pulse_cy - 2.0,
        &score_txt,
        15.0,
        true,
        alpha_scale((text_main.0, text_main.1, text_main.2, 255), op),
        None,
    );
    let hw = fonts.measure_width(pulse.headline, 7.8, true);
    fonts.draw_text_centered_y(
        pixmap,
        pulse_cx - hw * 0.5,
        pulse_cy + 11.0,
        pulse.headline,
        7.8,
        true,
        alpha_scale((text_dim.0, text_dim.1, text_dim.2, 240), op),
        None,
    );

    // 5. Moon + streak strip
    let strip_y = py + 86.0;
    let moon_lbl = format!(
        "{}  •  STREAK {}  •  {}",
        pulse.moon_label,
        ctx.streak_days,
        if ctx.weather.fetched_ok {
            ctx.weather.city.to_uppercase()
        } else if ctx.app_state.prayer_enabled {
            ctx.prayer_schedule.city.to_uppercase()
        } else {
            "FAILLAND".to_string()
        }
    );
    fonts.draw_text_centered_y(
        pixmap,
        px,
        strip_y,
        &moon_lbl,
        9.4,
        false,
        alpha_scale((text_dim.0, text_dim.1, text_dim.2, 236), op),
        Some(pw),
    );

    // 6. Gesture bars (full-width 0..100% sliders)
    let slider_y = (y + h - 74.0).max(strip_y + 12.0);
    let track_h = 12.0;
    let bar_w = (pw - 50.0).max(80.0);

    fonts.draw_text_centered_y(
        pixmap,
        px,
        slider_y - 10.0,
        "VOLUME",
        9.0,
        true,
        alpha_scale((text_dim.0, text_dim.1, text_dim.2, 232), op),
        None,
    );
    let vol_pct = ctx.cur_volume_pct.min(100) as f32;
    draw_horizon_value_bar(
        pixmap,
        px,
        slider_y,
        bar_w,
        track_h,
        vol_pct,
        (pal.sun.0, pal.sun.1, pal.sun.2),
        (255, 255, 255),
        text_main,
        op,
        ctx.horizon_drag == 1,
    );
    let vol_txt = if ctx.cur_volume_muted {
        if en { "MUTED".to_string() } else { "BISU".to_string() }
    } else {
        format!("{:.0}%", vol_pct)
    };
    let vw = fonts.measure_width(&vol_txt, 11.2, true);
    fonts.draw_text_centered_y(
        pixmap,
        px + pw - vw,
        slider_y + track_h * 0.5,
        &vol_txt,
        11.2,
        true,
        alpha_scale((text_main.0, text_main.1, text_main.2, 255), op),
        None,
    );
    hitmap.push(
        HitRect::new(px, slider_y - 7.0, bar_w, track_h + 14.0),
        UiAction::HorizonBar(1),
    );

    let bright_y = slider_y + 34.0;
    fonts.draw_text_centered_y(
        pixmap,
        px,
        bright_y - 10.0,
        if en { "BRIGHTNESS" } else { "KECERAHAN" },
        9.0,
        true,
        alpha_scale((text_dim.0, text_dim.1, text_dim.2, 232), op),
        None,
    );
    let bright_pct = ctx.cur_brightness_pct.min(100) as f32;
    draw_horizon_value_bar(
        pixmap,
        px,
        bright_y,
        bar_w,
        track_h,
        bright_pct,
        (m3.primary.0, m3.primary.1, m3.primary.2),
        (255, 255, 255),
        text_main,
        op,
        ctx.horizon_drag == 2,
    );
    let bright_txt = format!("{:.0}%", bright_pct);
    let bw = fonts.measure_width(&bright_txt, 11.2, true);
    fonts.draw_text_centered_y(
        pixmap,
        px + pw - bw,
        bright_y + track_h * 0.5,
        &bright_txt,
        11.2,
        true,
        alpha_scale((text_main.0, text_main.1, text_main.2, 255), op),
        None,
    );
    hitmap.push(
        HitRect::new(px, bright_y - 7.0, bar_w, track_h + 14.0),
        UiAction::HorizonBar(2),
    );

    // Quick-jump chips (only when the page is tall enough to hold them).
    let chips_y = y + h - 15.0;
    if chips_y > bright_y + track_h + 8.0 {
        let chips = [
            (if en { "Player" } else { "Player" }, ActiveTab::Media, 0u8),
            (if en { "Prayer" } else { "Sholat" }, ActiveTab::Prayer, 6u8),
            (if en { "Settings" } else { "Atur" }, ActiveTab::Settings, 0u8),
        ];
        let mut chip_x = px + pw;
        for (lbl, tab, _k) in chips.iter().rev() {
            let tw = fonts.measure_width(lbl, 9.2, true) + 20.0;
            chip_x -= tw;
            let rect = HitRect::new(chip_x, chips_y - 9.0, tw, 18.0);
            let hov = rect.contains(ctx.hover_x, ctx.hover_y);
            fill_round_rect(
                pixmap,
                rect.x,
                rect.y,
                rect.w,
                rect.h,
                rect.h * 0.5,
                alpha_scale(
                    (
                        text_main.0,
                        text_main.1,
                        text_main.2,
                        if hov { 62 } else { 36 },
                    ),
                    op,
                ),
            );
            fonts.draw_text_centered_y(
                pixmap,
                rect.x + 10.0,
                rect.y + rect.h * 0.5,
                lbl,
                9.2,
                true,
                alpha_scale((text_main.0, text_main.1, text_main.2, 245), op),
                None,
            );
            hitmap.push(rect, UiAction::SelectTab(*tab));
            chip_x -= 6.0;
        }
    }
}

/// Maps a pointer x within a horizon bar rect to a 0..=100 percent value.
pub fn horizon_bar_percent_at(rect: &HitRect, px: f32) -> u32 {
    if rect.w <= 1.0 {
        return 0;
    }
    let frac = ((px - rect.x) / rect.w).clamp(0.0, 1.0);
    (frac * 100.0).round() as u32
}

#[allow(dead_code)]
/// Applies a signed `-1..1` horizon handle to a current percent value (used for
/// relative nudges such as the scroll-driven gesture path).
pub fn horizon_nudge_percent(current: u32, dx: f32, half_width: f32, dead_zone: f32) -> u32 {
    let v = horizon_offset_to_value(dx, half_width, dead_zone);
    let next = current as f32 + v * 40.0;
    next.round().clamp(0.0, 100.0) as u32
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::runtime::{ActiveTab, RuntimeContext};
    use crate::state::AppState;
    use std::f32::consts::PI;

    #[test]
    fn horizon_bar_percent_maps_full_track() {
        let rect = HitRect::new(100.0, 200.0, 200.0, 12.0);
        assert_eq!(horizon_bar_percent_at(&rect, rect.x), 0);
        assert_eq!(horizon_bar_percent_at(&rect, rect.x - 40.0), 0);
        assert_eq!(horizon_bar_percent_at(&rect, rect.x + rect.w * 0.5), 50);
        assert_eq!(horizon_bar_percent_at(&rect, rect.x + rect.w), 100);
        assert_eq!(horizon_bar_percent_at(&rect, rect.x + rect.w + 50.0), 100);
    }

    #[test]
    fn horizon_nudge_respects_dead_zone() {
        assert_eq!(horizon_nudge_percent(50, 2.0, 100.0, 0.15), 50);
        assert!(horizon_nudge_percent(50, 100.0, 100.0, 0.0) > 80);
        assert!(horizon_nudge_percent(50, -100.0, 100.0, 0.0) < 20);
    }

    #[test]
    fn horizon_backdrop_paints_clipped_sky() {
        let mut pm = Pixmap::new(420, 220).unwrap();
        let mut fonts = FontEngine::load().expect("font");
        let mut ctx = RuntimeContext::new(
            AppState::default(),
            crate::prayer::calculate_prayer_schedule_for_region(
                &crate::prayer::INDONESIAN_CITIES[0].to_region(),
            ),
            vec![crate::prayer::INDONESIAN_CITIES[0].to_region()],
        );
        ctx.expanded = true;
        ctx.active_tab = crate::runtime::ActiveTab::Horizon;
        ctx.cur_w = 620.0;
        ctx.cur_h = 252.0;
        ctx.expanded_target_h = 252.0;
        let mut hitmap = UiHitMap::default();
        draw_page_horizon(&mut pm, &mut fonts, &ctx, &mut hitmap, 20.0, 16.0, 380.0, 190.0, 1.0);
        // The card should be opaque in its middle and have registered two bars
        let mid = pm.data()[((16 + 95) * 420 + (20 + 190)) * 4 + 3];
        assert!(mid > 200, "horizon card alpha {mid}");
        assert!(hitmap
            .items
            .iter()
            .any(|(_, a)| *a == UiAction::HorizonBar(1)));
        assert!(hitmap
            .items
            .iter()
            .any(|(_, a)| *a == UiAction::HorizonBar(2)));
        assert!(hitmap
            .items
            .iter()
            .any(|(_, a)| matches!(a, UiAction::SelectTab(_))));
    }
}
