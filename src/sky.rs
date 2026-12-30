//! Failand Sky Engine — a lightweight, GPU-free procedural sky shader rendered
//! with `tiny-skia` gradients, clipped to the island silhouette, plus a hand-drawn
//! crisp sun/moon/stars layer. Everything is deterministic so unit tests can
//! pixel-assert it.

use chrono::{Datelike, Timelike};
use tiny_skia::{
    Color, FillRule, GradientStop, LineCap, LineJoin, LinearGradient, Paint, PathBuilder, Pixmap,
    Point, SpreadMode, Stroke, Transform,
};

use crate::dawn::{sky_palette_for_time, sky_palette_now, SkyPalette};

/// Number of twinkling stars in the procedural night sky.
const STAR_COUNT: usize = 26;

/// Deterministic pseudo-random helper (no external RNG, zero allocations).
#[inline]
fn hash01(seed: u32) -> f32 {
    let mut x = seed.wrapping_mul(0x9E3779B9);
    x ^= x >> 16;
    x = x.wrapping_mul(0x85EBCA6B);
    x ^= x >> 13;
    x = x.wrapping_mul(0xC2B2AE35);
    x ^= x >> 16;
    (x & 0xFFFFFF) as f32 / 0xFFFFFF as f32
}

fn alpha(color: (u8, u8, u8), a: u8) -> Color {
    Color::from_rgba8(color.0, color.1, color.2, a)
}

/// Painter that respects the clip mask during the hero body pass (See `show_body`).
/// NOTE: the actual mask clipping is applied by passing `Some(mask)` to every
/// `fill_path` call below; this helper exists so the shared tail of `paint_sky`
/// reads cleanly.
#[inline]
fn with_mask(mask: &tiny_skia::Mask) -> Option<&tiny_skia::Mask> {
    Some(mask)
}

/// Paints the full Failand sky (gradient + glow + stars + sun/moon + horizon
/// haze) into `pixmap`, clipped to `mask` (normally the island silhouette mask).
///
/// `phase` drives the breathing glow and star twinkle (seconds-ish float).
#[allow(clippy::too_many_arguments)]
pub fn paint_sky(
    pixmap: &mut Pixmap,
    mask: &tiny_skia::Mask,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    pal: &SkyPalette,
    hour: f64,
    phase: f32,
    op: f32,
    show_body: bool,
    tilt: f32,
) {
    let op = op.clamp(0.0, 1.0);
    if op <= 0.01 || w <= 2.0 || h <= 2.0 {
        return;
    }
    let sa = |base: u8| -> u8 { ((base as f32) * op).round().clamp(0.0, 255.0) as u8 };

    // ------------------------------------------------------------------
    // 1. Base vertical gradient: top -> mid -> horizon
    // ------------------------------------------------------------------
    let Some(shader) = LinearGradient::new(
        Point::from_xy(x, y),
        Point::from_xy(x, y + h),
        vec![
            GradientStop::new(0.0, alpha(pal.top, sa(255))),
            GradientStop::new(0.52, alpha(pal.mid, sa(255))),
            GradientStop::new(1.0, alpha(pal.horizon, sa(255))),
        ],
        SpreadMode::Pad,
        Transform::identity(),
    ) else {
        return;
    };
    if let Some(rect) = tiny_skia::Rect::from_xywh(x, y, w, h) {
        let mut paint = Paint::default();
        paint.shader = shader;
        paint.anti_alias = true;
        let path = PathBuilder::from_rect(rect);
        pixmap.fill_path(&path, &paint, FillRule::Winding, Transform::identity(), Some(mask));
    }

    // ------------------------------------------------------------------
    // 2. Horizon glow band (warm dawn/dusk haze + breathing pulse)
    // ------------------------------------------------------------------
    let breathe = 0.86 + 0.14 * (phase * 0.9).sin();
    let glow_h = (h * 0.46).max(18.0);
    if let Some(shader) = LinearGradient::new(
        Point::from_xy(x, y + h - glow_h),
        Point::from_xy(x, y + h),
        vec![
            GradientStop::new(0.0, alpha(pal.glow, 0)),
            GradientStop::new(0.62, alpha(pal.glow, sa((70.0 * breathe).min(150.0) as u8))),
            GradientStop::new(1.0, alpha(pal.glow, sa(150))),
        ],
        SpreadMode::Pad,
        Transform::identity(),
    ) {
        if let Some(rect) = tiny_skia::Rect::from_xywh(x, y + h - glow_h, w, glow_h) {
            let mut paint = Paint::default();
            paint.shader = shader;
            paint.anti_alias = true;
            let path = PathBuilder::from_rect(rect);
            pixmap.fill_path(&path, &paint, FillRule::Winding, Transform::identity(), Some(mask));
        }
    }

    // ------------------------------------------------------------------
    // 3. Stars (only visible when star_alpha is meaningful)
    // ------------------------------------------------------------------
    if pal.star_alpha > 0.02 {
        let mut pb = PathBuilder::new();
        let mut any = false;
        for i in 0..STAR_COUNT {
            let rx = hash01(1000 + i as u32);
            let ry = hash01(2000 + i as u32);
            let size = 0.55 + hash01(3000 + i as u32) * 1.15;
            let twinkle = 0.55 + 0.45 * (phase * (1.1 + rx * 1.7) + i as f32 * 1.31).sin();
            let sx = x + 8.0 + rx * (w - 16.0);
            let sy = y + 5.0 + ry * (h * 0.62);
            let r = size * (0.7 + 0.5 * twinkle);
            if let Some(c) = PathBuilder::from_circle(sx, sy, r) {
                pb.push_path(&c);
                any = true;
            }
        }
        if any {
            if let Some(stars) = pb.finish() {
                let a = sa((110.0 * pal.star_alpha).min(255.0) as u8);
                let mut paint = Paint::default();
                paint.set_color(alpha((236, 242, 255), a));
                paint.anti_alias = true;
                pixmap.fill_path(
                    &stars,
                    &paint,
                    FillRule::Winding,
                    Transform::identity(),
                    Some(mask),
                );
            }
        }
    }

    // ------------------------------------------------------------------
    // 4. Sun / Moon on a smooth arc across the sky
    // ------------------------------------------------------------------
    let hour_mod = hour.rem_euclid(24.0);
    // Map the daylight arc from sunrise (~05:30) to sunset (~19:30).
    let arc_t = ((hour - 5.5) / 14.0).clamp(0.0, 1.0) as f32;
    let is_day = hour_mod >= 5.5 && hour_mod < 19.5;
    let body_x = x + 16.0 + arc_t * (w - 32.0);
    let arc_lift = (std::f32::consts::PI * arc_t).sin();
    let body_y = if is_day {
        y + h * (0.92 - arc_lift * 0.72)
    } else {
        // Moon sits high and calm during the night.
        let moon_t = if hour_mod < 5.5 {
            (hour_mod + 24.0 - 19.5) / 10.0
        } else {
            (hour_mod - 19.5) / 10.0
        }
        .clamp(0.0, 1.0) as f32;
        let lift = (std::f32::consts::PI * moon_t).sin();
        y + h * (0.90 - lift * 0.62)
    };

    if !show_body {
        // Hero orb: a large, soft-bloomed sun (day) or crescent moon (night)
        // positioned on the arc, drawn straight onto the live sky.
        let orb_r = (h * 0.10).clamp(11.0, 20.0);
        let glow_r = orb_r * 3.2;
        // Calm, uncluttered spot above the horizon strip.
        let body_x = x + w * 0.55 + tilt * w * 0.07;
        let body_y = y + h * 0.30;
        if let Some(bloom) = PathBuilder::from_circle(body_x, body_y, glow_r) {
            let mut paint = Paint::default();
            paint.set_color(alpha(pal.sun, sa(if is_day { 30 } else { 22 })));
            paint.anti_alias = true;
            pixmap.fill_path(&bloom, &paint, FillRule::Winding, Transform::identity(), with_mask(mask));
        }
        if let Some(bloom2) = PathBuilder::from_circle(body_x, body_y, orb_r * 1.7) {
            let mut paint = Paint::default();
            paint.set_color(alpha(pal.sun, sa(if is_day { 54 } else { 40 })));
            paint.anti_alias = true;
            pixmap.fill_path(&bloom2, &paint, FillRule::Winding, Transform::identity(), with_mask(mask));
        }
        if is_day {
            if let Some(disc) = PathBuilder::from_circle(body_x, body_y, orb_r) {
                let mut paint = Paint::default();
                paint.set_color(alpha((255, 248, 224), sa(252)));
                paint.anti_alias = true;
                pixmap.fill_path(&disc, &paint, FillRule::Winding, Transform::identity(), with_mask(mask));
            }
        } else {
            let mut pb = PathBuilder::new();
            if let Some(outer) = PathBuilder::from_circle(body_x, body_y, orb_r * 0.82) {
                pb.push_path(&outer);
            }
            if let Some(inner) =
                PathBuilder::from_circle(body_x + orb_r * 0.34, body_y - orb_r * 0.18, orb_r * 0.70)
            {
                pb.push_path(&inner);
            }
            if let Some(moon_path) = pb.finish() {
                let mut paint = Paint::default();
                paint.set_color(alpha((236, 242, 255), sa(250)));
                paint.anti_alias = true;
                pixmap.fill_path(
                    &moon_path,
                    &paint,
                    FillRule::EvenOdd,
                    Transform::identity(),
                    with_mask(mask),
                );
            }
        }
        // A single soft cloud drifting across the sky
        for (cx_f, cy_f, cw) in [(0.38f32, 0.30f32, 26.0f32), (0.78f32, 0.46f32, 16.0f32)] {
            let cx = x + cx_f * w;
            let cy = y + cy_f * h;
            let drift = ((phase * 0.32 + cx_f * 7.0).sin() * 3.0) as f32 - tilt * w * 0.06;
            if let Some(p) = crate::ui_renderer::rounded_rect_path(cx + drift, cy, cw, 5.0, 2.5) {
                let mut paint = Paint::default();
                paint.set_color(alpha((255, 255, 255), sa(if is_day { 88 } else { 34 })));
                paint.anti_alias = true;
                pixmap.fill_path(&p, &paint, FillRule::Winding, Transform::identity(), with_mask(mask));
            }
        }
    } else if is_day {
        // Soft sun bloom + crisp disc
        let r = (h * 0.085).clamp(6.0, 15.0);
        if let Some(bloom) = tiny_skia::PathBuilder::from_circle(body_x, body_y, r * 2.6) {
            let mut paint = Paint::default();
            paint.set_color(alpha(pal.sun, sa(46)));
            paint.anti_alias = true;
            pixmap.fill_path(
                &bloom,
                &paint,
                FillRule::Winding,
                Transform::identity(),
                Some(mask),
            );
        }
        if let Some(disc) = PathBuilder::from_circle(body_x, body_y, r) {
            let mut paint = Paint::default();
            paint.set_color(alpha(pal.sun, sa(250)));
            paint.anti_alias = true;
            pixmap.fill_path(
                &disc,
                &paint,
                FillRule::Winding,
                Transform::identity(),
                Some(mask),
            );
        }
        // A couple of flat cloud puffs for the day look (Material 3 flat style)
        let cloud_a = sa(70);
        let cloud = [(0.24f32, 0.36f32, 22.0f32), (0.70f32, 0.28f32, 16.0f32)];
        for (cx_f, cy_f, cw) in cloud {
            let cx = x + cx_f * w;
            let cy = y + cy_f * h;
            let drift = ((phase * 0.35 + cx_f * 6.0).sin() * 2.2) as f32;
            if let Some(p) = crate::ui_renderer::rounded_rect_path(cx + drift, cy, cw, 5.5, 2.8) {
                let mut paint = Paint::default();
                paint.set_color(alpha((255, 255, 255), cloud_a));
                paint.anti_alias = true;
                pixmap.fill_path(&p, &paint, FillRule::Winding, Transform::identity(), Some(mask));
            }
        }
    } else {
        // Crescent moon via path difference (outer disc minus offset disc).
        let r = (h * 0.075).clamp(5.5, 12.0);
        let phase_m = crate::dawn::moon_phase_for_date(
            chrono::Local::now().year(),
            chrono::Local::now().month(),
            chrono::Local::now().day(),
        );
        let mut pb = PathBuilder::new();
        if let Some(outer) = PathBuilder::from_circle(body_x, body_y, r) {
            pb.push_path(&outer);
        }
        // Offset carved circle amount grows near full moon (phase 0.5) -> thin crescent.
        let carve_off = (r * 1.55) * (1.0 - (phase_m - 0.5).abs() * 2.0).clamp(0.18, 1.0);
        if let Some(inner) =
            PathBuilder::from_circle(body_x + carve_off * 0.82, body_y - carve_off * 0.32, r * 0.94)
        {
            pb.push_path(&inner);
        }
        if let Some(moon_path) = pb.finish() {
            let mut paint = Paint::default();
            paint.set_color(alpha((228, 236, 255), sa(235)));
            paint.anti_alias = true;
            pixmap.fill_path(
                &moon_path,
                &paint,
                FillRule::EvenOdd,
                Transform::identity(),
                Some(mask),
            );
        }
    }

    // ------------------------------------------------------------------
    // 5. Ground silhouette: two soft rolling hills anchored to the bottom
    // ------------------------------------------------------------------
    let hill_h = (h * 0.20).max(8.0);
    let mut hill = PathBuilder::new();
    let base_y = y + h + 1.0;
    hill.move_to(x - 2.0, base_y);
    hill.cubic_to(
        x + w * 0.18,
        y + h - hill_h * 1.25,
        x + w * 0.38,
        y + h - hill_h * 0.45,
        x + w * 0.55,
        y + h - hill_h * 0.85,
    );
    hill.cubic_to(
        x + w * 0.72,
        y + h - hill_h * 1.20,
        x + w * 0.88,
        y + h - hill_h * 0.55,
        x + w + 2.0,
        y + h - hill_h * 0.95,
    );
    hill.line_to(x + w + 2.0, base_y);
    hill.close();
    if let Some(hill_path) = hill.finish() {
        let shade = (pal.horizon.0 / 9, pal.horizon.1 / 9, pal.horizon.2 / 9);
        let mut paint = Paint::default();
        paint.set_color(alpha(shade, sa(215)));
        paint.anti_alias = true;
        pixmap.fill_path(
            &hill_path,
            &paint,
            FillRule::Winding,
            Transform::identity(),
            Some(mask),
        );
    }

    // Subtle top vignette so the sky melts into the header seamlessly.
    if let Some(shader) = LinearGradient::new(
        Point::from_xy(x, y),
        Point::from_xy(x, y + h * 0.34),
        vec![
            GradientStop::new(0.0, Color::from_rgba8(0, 0, 0, sa(150))),
            GradientStop::new(1.0, Color::from_rgba8(0, 0, 0, 0)),
        ],
        SpreadMode::Pad,
        Transform::identity(),
    ) {
        if let Some(rect) = tiny_skia::Rect::from_xywh(x, y, w, h * 0.34) {
            let mut paint = Paint::default();
            paint.shader = shader;
            paint.anti_alias = true;
            let path = PathBuilder::from_rect(rect);
            pixmap.fill_path(&path, &paint, FillRule::Winding, Transform::identity(), Some(mask));
        }
    }
}

/// Paints the compact-bar version of the sky (no ground hills, just gradient,
/// glow, stars and a small sun/moon dot) so the compact island has a living
/// horizon strip too.
#[allow(clippy::too_many_arguments)]
pub fn paint_compact_sky(
    pixmap: &mut Pixmap,
    mask: &tiny_skia::Mask,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    pal: &SkyPalette,
    phase: f32,
    op: f32,
) {
    let op = op.clamp(0.0, 1.0);
    if op <= 0.01 || w <= 2.0 || h <= 2.0 {
        return;
    }
    let sa = |base: u8| -> u8 { ((base as f32) * op).round().clamp(0.0, 255.0) as u8 };
    let Some(shader) = LinearGradient::new(
        Point::from_xy(x, y),
        Point::from_xy(x, y + h),
        vec![
            GradientStop::new(0.0, alpha(pal.top, sa(110))),
            GradientStop::new(0.6, alpha(pal.mid, sa(74))),
            GradientStop::new(1.0, alpha(pal.horizon, sa(52))),
        ],
        SpreadMode::Pad,
        Transform::identity(),
    ) else {
        return;
    };
    if let Some(rect) = tiny_skia::Rect::from_xywh(x, y, w, h) {
        let mut paint = Paint::default();
        paint.shader = shader;
        paint.anti_alias = true;
        let path = PathBuilder::from_rect(rect);
        pixmap.fill_path(&path, &paint, FillRule::Winding, Transform::identity(), Some(mask));
    }
    // Tiny sun/moon dot inside the compact bar
    let dot_x = x + w - 16.0;
    let dot_y = y + h * 0.5;
    let breathe = 0.85 + 0.15 * (phase * 0.9).sin();
    let dot_r = 3.4 * breathe as f32;
    if let Some(dot) = PathBuilder::from_circle(dot_x, dot_y, dot_r) {
        let mut paint = Paint::default();
        paint.set_color(alpha(if pal.daylight > 0.4 { pal.sun } else { (228, 236, 255) }, sa(220)));
        paint.anti_alias = true;
        pixmap.fill_path(&dot, &paint, FillRule::Winding, Transform::identity(), Some(mask));
    }
}

/// Builds a silhouette mask for the island at `(x0, y0, w, h)` with style and
/// corner radius. Returns `None` for shapes too small.
pub fn build_island_mask(
    pixmap_w: u32,
    pixmap_h: u32,
    x0: f32,
    y0: f32,
    w: f32,
    h: f32,
    style: &str,
    ear_r: f32,
    shape_r: f32,
    is_bottom: bool,
) -> Option<tiny_skia::Mask> {
    let _mask = tiny_skia::Mask::new(pixmap_w, pixmap_h)?;
    let mut scratch = Pixmap::new(pixmap_w, pixmap_h)?;
    let path = if style == "notch" {
        if is_bottom {
            crate::ui_renderer::bottom_notch_path(x0, y0 + h, w, h - 1.0, ear_r, shape_r)
        } else {
            crate::ui_renderer::notch_path(x0, w, h - 1.0, ear_r, shape_r)
        }
    } else {
        crate::ui_renderer::rounded_rect_path(x0, y0 + 1.0, w, h - 2.0, shape_r)
    }?;
    let mut paint = Paint::default();
    paint.set_color(Color::from_rgba8(255, 255, 255, 255));
    paint.anti_alias = true;
    scratch.fill_path(
        &path,
        &paint,
        FillRule::Winding,
        Transform::identity(),
        None,
    );
    Some(tiny_skia::Mask::from_pixmap(
        scratch.as_ref(),
        tiny_skia::MaskType::Alpha,
    ))
}

/// Convenience: hour as f64 from the local clock.
pub fn local_hour_f64() -> f64 {
    let now = chrono::Local::now();
    now.hour() as f64 + now.minute() as f64 / 60.0 + now.second() as f64 / 3600.0
}

#[allow(dead_code)]
/// Cached palette helper so renders without a second tick stay cheap.
pub fn current_palette(ctx: &crate::runtime::RuntimeContext) -> SkyPalette {
    let hour = local_hour_f64();
    if (ctx.sky_cache_secs - hour).abs() > 0.004 {
        let _ = sky_palette_now();
    }
    sky_palette_for_time(hour)
}

/// Draws a decorative sun/moon icon used by the Horizon page header (small, crisp).
pub fn draw_sky_glyph(pixmap: &mut Pixmap, cx: f32, cy: f32, size: f32, pal: &SkyPalette, op: f32) {
    let r = size * 0.5;
    let op = op.clamp(0.0, 1.0);
    if pal.daylight > 0.35 {
        let mut paint = Paint::default();
        paint.set_color(alpha(pal.sun, (255.0 * op) as u8));
        paint.anti_alias = true;
        if let Some(c) = PathBuilder::from_circle(cx, cy, r * 0.62) {
            pixmap.fill_path(&c, &paint, FillRule::Winding, Transform::identity(), None);
        }
        let stroke = Stroke {
            width: (size * 0.09).max(1.1),
            line_cap: LineCap::Round,
            line_join: LineJoin::Round,
            ..Stroke::default()
        };
        for i in 0..8 {
            let a = (i as f32) * std::f32::consts::PI / 4.0;
            let mut pb = PathBuilder::new();
            pb.move_to(cx + a.cos() * r * 0.86, cy + a.sin() * r * 0.86);
            pb.line_to(cx + a.cos() * r * 1.18, cy + a.sin() * r * 1.18);
            if let Some(p) = pb.finish() {
                pixmap.stroke_path(&p, &paint, &stroke, Transform::identity(), None);
            }
        }
    } else {
        let mut pb = PathBuilder::new();
        if let Some(outer) = PathBuilder::from_circle(cx, cy, r * 0.78) {
            pb.push_path(&outer);
        }
        if let Some(inner) = PathBuilder::from_circle(cx + r * 0.36, cy - r * 0.20, r * 0.66) {
            pb.push_path(&inner);
        }
        if let Some(p) = pb.finish() {
            let mut paint = Paint::default();
            paint.set_color(alpha((230, 237, 255), (245.0 * op) as u8));
            paint.anti_alias = true;
            pixmap.fill_path(&p, &paint, FillRule::EvenOdd, Transform::identity(), None);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sky_engine_paints_all_phases_within_mask() {
        let mut pm = Pixmap::new(300, 120).unwrap();
        let mask = build_island_mask(300, 120, 20.0, 10.0, 260.0, 90.0, "pill", 0.0, 18.0, false)
            .expect("mask");
        for hour in [2.0, 6.0, 9.0, 12.0, 17.5, 18.5, 22.0] {
            pm.data_mut().fill(0);
            let pal = sky_palette_for_time(hour);
            paint_sky(&mut pm, &mask, 20.0, 10.0, 260.0, 90.0, &pal, hour, 1.3, 1.0, true, 0.0);
            // Inside the mask we must see opaque pixels
            let inside = pm.data()[((10 + 45) * 300 + 150) * 4 + 3];
            assert!(inside > 200, "hour {hour} inside alpha {inside}");
            // Outside the mask must remain transparent (clipped)
            let outside = pm.data()[(2 * 300 + 2) * 4 + 3];
            assert_eq!(outside, 0, "hour {hour} leaked outside mask");
        }
    }

    #[test]
    fn compact_sky_and_glyph_render_cleanly() {
        let mut pm = Pixmap::new(180, 40).unwrap();
        let mask = build_island_mask(180, 40, 10.0, 4.0, 160.0, 32.0, "pill", 0.0, 16.0, false)
            .expect("mask");
        let pal = sky_palette_for_time(12.0);
        paint_compact_sky(&mut pm, &mask, 10.0, 4.0, 160.0, 32.0, &pal, 0.6, 1.0);
        assert!(pm.data()[((4 + 16) * 180 + 90) * 4 + 3] > 30);

        let mut deep = Pixmap::new(40, 40).unwrap();
        draw_sky_glyph(&mut deep, 20.0, 20.0, 18.0, &pal, 1.0);
        let solid = deep.data().chunks(4).filter(|p| p[3] > 200).count();
        assert!(solid > 20, "sun glyph produced {solid} solid pixels");
    }

    #[test]
    fn mask_round_trip_for_notch_and_pill_styles() {
        for style in ["notch", "pill", "dock"] {
            for bottom in [false, true] {
                let mut pm = Pixmap::new(200, 100).unwrap();
                let mask = build_island_mask(200, 100, 40.0, 0.0, 120.0, 40.0, style, 12.0, 18.0, bottom)
                    .expect("mask");
                let pal = sky_palette_for_time(12.0);
                paint_sky(&mut pm, &mask, 40.0, 0.0, 120.0, 40.0, &pal, 12.0, 0.0, 1.0, true, 0.0);
                let has_any = pm.data().chunks(4).any(|p| p[3] > 120);
                assert!(has_any, "style {style} bottom={bottom} produced nothing");
            }
        }
    }

    #[test]
    fn dump_brand_icon_png_when_requested() {
        let Some(out) = std::env::var("FAILLAND_ICON_OUT").ok() else { return; };
        let size = 256u32;
        let mut pm = Pixmap::new(size, size).unwrap();
        let mut img = image::RgbaImage::new(size, size);
        // squircle mask
        let mask = {
            let mut scratch = Pixmap::new(size, size).unwrap();
            let path = crate::ui_renderer::rounded_rect_path(16.0, 16.0, 224.0, 224.0, 56.0).unwrap();
            let mut paint = Paint::default();
            paint.set_color(Color::from_rgba8(255, 255, 255, 255));
            paint.anti_alias = true;
            scratch.fill_path(&path, &paint, FillRule::Winding, Transform::identity(), None);
            tiny_skia::Mask::from_pixmap(scratch.as_ref(), tiny_skia::MaskType::Alpha)
        };
        let pal = sky_palette_for_time(6.35);
        crate::sky::paint_sky(&mut pm, &mask, 16.0, 16.0, 224.0, 224.0, &pal, 6.35, 0.4, 1.0, false, 0.0);
        // notch silhouette
        if let Some(notch) = crate::ui_renderer::rounded_rect_path(56.0, 16.0, 144.0, 40.0, 26.0) {
            let mut paint = Paint::default();
            paint.set_color(Color::from_rgba8(5, 6, 10, 255));
            paint.anti_alias = true;
            pm.fill_path(&notch, &paint, FillRule::Winding, Transform::identity(), None);
        }
        // tiny horizon bar
        if let Some(bar) = crate::ui_renderer::rounded_rect_path(84.0, 38.0, 76.0, 7.0, 3.5) {
            let mut paint = Paint::default();
            paint.set_color(Color::from_rgba8(255, 255, 255, 42));
            paint.anti_alias = true;
            pm.fill_path(&bar, &paint, FillRule::Winding, Transform::identity(), None);
        }
        if let Some(fill) = crate::ui_renderer::rounded_rect_path(84.0, 38.0, 52.0, 7.0, 3.5) {
            let mut paint = Paint::default();
            paint.set_color(Color::from_rgba8(255, 212, 137, 255));
            paint.anti_alias = true;
            pm.fill_path(&fill, &paint, FillRule::Winding, Transform::identity(), None);
        }
        if let Some(knob) = PathBuilder::from_circle(136.0, 41.5, 6.0) {
            let mut paint = Paint::default();
            paint.set_color(Color::from_rgba8(255, 255, 255, 255));
            paint.anti_alias = true;
            pm.fill_path(&knob, &paint, FillRule::Winding, Transform::identity(), None);
        }
        for (i, px) in pm.data().chunks(4).enumerate() {
            let x = (i as u32) % size;
            let y = (i as u32) / size;
            img.put_pixel(x, y, image::Rgba([px[0], px[1], px[2], px[3]]));
        }
        let _ = img.save(out);
    }
}
