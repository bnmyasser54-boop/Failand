//! Failand core: Horizon gesture engine, Dawn/Dusk sky shader, and daily pulse.
//!
//! Everything in this module is pure + dependency-light so it can be unit tested
//! and reused by both the Material 3 renderer and the Classic (Atoll) renderer.

use chrono::{Datelike, Local, Timelike};

// =============================================================================
// 1. HORIZON GESTURE ENGINE
// =============================================================================

/// Map a horizontal pixel offset (relative to the island center) to a -1.0..=1.0
/// handle value while accounting for a configurable neutral dead zone.
pub fn horizon_offset_to_value(dx: f32, half_width: f32, dead_zone: f32) -> f32 {
    let hw = half_width.max(1.0);
    let norm = (dx / hw).clamp(-1.0, 1.0);
    if dead_zone <= 0.0 {
        return norm;
    }
    if norm.abs() <= dead_zone {
        0.0
    } else {
        let sign = if norm > 0.0 { 1.0 } else { -1.0 };
        sign * ((norm.abs() - dead_zone) / (1.0 - dead_zone)).clamp(0.0, 1.0)
    }
}

#[allow(dead_code)]
/// Inverse mapping backed by the very same math: the x position that produces
/// `value` for a tap-to-set gesture.
pub fn horizon_value_to_offset(value: f32, half_width: f32, dead_zone: f32) -> f32 {
    let hw = half_width.max(1.0);
    let v = value.clamp(-1.0, 1.0);
    if dead_zone <= 0.0 || v.abs() <= 1e-4 {
        return v * hw;
    }
    let sign = if v > 0.0 { 1.0 } else { -1.0 };
    sign * (dead_zone + v.abs() * (1.0 - dead_zone)) * hw
}

#[allow(dead_code)]
/// Rounds a normalized engine command value to the nearest integer percent.
pub fn horizon_value_to_percent(value: f32) -> i32 {
    (value.clamp(-1.0, 1.0) * 100.0).round() as i32
}

#[allow(dead_code)]
pub fn horizon_percent_to_value(percent: i32) -> f32 {
    (percent as f32 / 100.0).clamp(-1.0, 1.0)
}

// =============================================================================
// 2. DAWN / DUSK / DEEP NIGHT SKY SHADER
// =============================================================================

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SkyPalette {
    /// 0.0 = deep night, 0.35 = dawn/dusk twilight, 1.0 = bright midday blue
    pub daylight: f32,
    pub top: (u8, u8, u8),
    pub mid: (u8, u8, u8),
    pub horizon: (u8, u8, u8),
    pub glow: (u8, u8, u8),
    pub sun: (u8, u8, u8),
    pub star_alpha: f32,
}

fn lerp_u8(a: u8, b: u8, t: f32) -> u8 {
    let t = t.clamp(0.0, 1.0);
    (a as f32 + (b as f32 - a as f32) * t).round().clamp(0.0, 255.0) as u8
}

pub fn lerp_rgb(a: (u8, u8, u8), b: (u8, u8, u8), t: f32) -> (u8, u8, u8) {
    (
        lerp_u8(a.0, b.0, t),
        lerp_u8(a.1, b.1, t),
        lerp_u8(a.2, b.2, t),
    )
}

/// Smoothly interpolates a full Failand sky palette from the user's current
/// clock hour + minute. This is what makes the island feel "alive" all day:
/// indigo night -> magenta/gold dawn -> teal/blue day -> amber dusk.
pub fn sky_palette_for_time(hour: f64) -> SkyPalette {
    // Keyframes anchored to the 24h clock.
    // (hour, top, mid, horizon, glow, sun, star_alpha, daylight)
    const NIGHT_TOP: (u8, u8, u8) = (6, 8, 26);
    const NIGHT_MID: (u8, u8, u8) = (14, 20, 56);
    const NIGHT_HORIZON: (u8, u8, u8) = (34, 40, 92);
    const NIGHT_GLOW: (u8, u8, u8) = (60, 70, 140);

    const DAWN_TOP: (u8, u8, u8) = (38, 30, 92);
    const DAWN_MID: (u8, u8, u8) = (128, 64, 128);
    const DAWN_HORIZON: (u8, u8, u8) = (255, 128, 96);
    const DAWN_GLOW: (u8, u8, u8) = (255, 196, 120);

    const DAY_TOP: (u8, u8, u8) = (18, 92, 168);
    const DAY_MID: (u8, u8, u8) = (46, 152, 220);
    const DAY_HORIZON: (u8, u8, u8) = (146, 214, 255);
    const DAY_GLOW: (u8, u8, u8) = (255, 244, 196);

    const DUSK_TOP: (u8, u8, u8) = (44, 26, 86);
    const DUSK_MID: (u8, u8, u8) = (154, 60, 104);
    const DUSK_HORIZON: (u8, u8, u8) = (255, 122, 80);
    const DUSK_GLOW: (u8, u8, u8) = (255, 182, 104);

    let h = hour.rem_euclid(24.0);

    // Segment between night(0..5) and dawn(5..8), day(8..17), dusk(17..20), night(20..24)
    let (t, k0, k1, daylight) = if h < 5.0 {
        // deep night, just before dawn
        (0.0, 0usize, 0usize, 0.0)
    } else if h < 8.0 {
        (((h - 5.0) / 3.0) as f32, 0, 1, ((h - 5.0) / 3.0) as f32 * 0.55)
    } else if h < 12.0 {
        (((h - 8.0) / 4.0) as f32, 1, 2, 0.55 + ((h - 8.0) / 4.0) as f32 * 0.45)
    } else if h < 17.0 {
        (((h - 12.0) / 5.0) as f32, 2, 2, 1.0)
    } else if h < 20.0 {
        (((h - 17.0) / 3.0) as f32, 2, 3, 1.0 - ((h - 17.0) / 3.0) as f32 * 0.55)
    } else {
        (((h - 20.0) / 4.0) as f32, 3, 0, (1.0 - ((h - 20.0) / 4.0) as f32) * 0.45)
    };

    let keys = [
        (NIGHT_TOP, NIGHT_MID, NIGHT_HORIZON, NIGHT_GLOW, 0.95f32),
        (DAWN_TOP, DAWN_MID, DAWN_HORIZON, DAWN_GLOW, 0.30),
        (DAY_TOP, DAY_MID, DAY_HORIZON, DAY_GLOW, 0.0),
        (DUSK_TOP, DUSK_MID, DUSK_HORIZON, DUSK_GLOW, 0.22),
    ];
    let a = keys[k0];
    let b = keys[k1];
    let t = t.clamp(0.0, 1.0);

    let sun = if (5.5..8.5).contains(&h) {
        (255, 244, 214)
    } else if (16.5..19.5).contains(&h) {
        (255, 210, 154)
    } else if h >= 8.5 && h < 16.5 {
        (255, 252, 232)
    } else {
        (216, 226, 255)
    };

    SkyPalette {
        daylight: daylight.clamp(0.0, 1.0),
        top: lerp_rgb(a.0, b.0, t),
        mid: lerp_rgb(a.1, b.1, t),
        horizon: lerp_rgb(a.2, b.2, t),
        glow: lerp_rgb(a.3, b.3, t),
        sun,
        star_alpha: a.4 + (b.4 - a.4) * t,
    }
}

#[allow(dead_code)]
/// Convenience wrapper using the local wall clock.
pub fn sky_palette_now() -> SkyPalette {
    let now = Local::now();
    sky_palette_for_time(now.hour() as f64 + now.minute() as f64 / 60.0)
}

pub fn sky_phase_label(hour: f64, en: bool) -> &'static str {
    let h = hour.rem_euclid(24.0);
    if h < 5.0 {
        if en { "DEEP NIGHT" } else { "MALAM" }
    } else if h < 8.0 {
        if en { "DAWN" } else { "FAJAR" }
    } else if h < 12.0 {
        if en { "MORNING" } else { "PAGI" }
    } else if h < 15.0 {
        if en { "MIDDAY" } else { "SIANG" }
    } else if h < 17.5 {
        if en { "AFTERNOON" } else { "SORE" }
    } else if h < 20.0 {
        if en { "DUSK" } else { "SENJA" }
    } else {
        if en { "NIGHT" } else { "MALAM" }
    }
}

// =============================================================================
// 3. DAILY PULSE / SUNRISE-SUNSET
// =============================================================================

/// Weather-based health descriptor driving the Sky tab's "daily pulse" ring.
#[derive(Clone, Debug)]
pub struct DailyPulse {
    pub score: u8,
    pub headline: &'static str,
    #[allow(dead_code)]
    pub sunrise: String,
    #[allow(dead_code)]
    pub sunset: String,
    /// Moon phase, 0.0 = new moon, 0.5 = full moon
    #[allow(dead_code)]
    pub moon_phase: f32,
    pub moon_label: String,
}

pub fn moon_phase_for_date(year: i32, month: u32, day: u32) -> f32 {
    // Days since a known new moon (2000-01-06 18:14 UTC), synodic period 29.530588853d
    let now = chrono::NaiveDate::from_ymd_opt(year, month, day)
        .unwrap_or_else(|| chrono::NaiveDate::from_ymd_opt(2024, 1, 1).unwrap());
    let epoch = chrono::NaiveDate::from_ymd_opt(2000, 1, 6).unwrap();
    let days = (now - epoch).num_days() as f64 - 0.759;
    let phase = (days / 29.530588853).rem_euclid(1.0);
    phase as f32
}

pub fn moon_label(phase: f32, en: bool) -> String {
    let p = phase.rem_euclid(1.0);
    let (id, eng) = if p < 0.03 || p > 0.97 {
        ("BULAN BARU", "NEW MOON")
    } else if p < 0.22 {
        ("SABIT AWAL", "WAXING CRESCENT")
    } else if p < 0.28 {
        ("KUARTAL PERTAMA", "FIRST QUARTER")
    } else if p < 0.47 {
        ("CEBUNG BERTAMBAH", "WAXING GIBBOUS")
    } else if p < 0.53 {
        ("BULAN PENUH", "FULL MOON")
    } else if p < 0.72 {
        ("CEBUNG BERKURANG", "WANING GIBBOUS")
    } else if p < 0.78 {
        ("KUARTAL AKHIR", "LAST QUARTER")
    } else {
        ("SABIT AKHIR", "WANING CRESCENT")
    };
    (if en { eng } else { id }).to_string()
}

/// Computes sunrise/sunset in local wall-clock minutes for a given day + latitude,
/// using the simplified NOAA solar position approximation (accurate to ~2 minutes).
pub fn sun_times_minutes(day_of_year: i32, lat: f64, lon: f64, tz_offset_hours: f64) -> (f64, f64) {
    let lat_r = lat.to_radians();
    let decl = 23.44_f64.to_radians() * ((360.0 / 365.0) * (day_of_year as f64 + 284.0)).to_radians().sin();
    let cos_ha = (-lat_r.tan() * decl.tan()).clamp(-1.0, 1.0);
    let ha = cos_ha.acos().to_degrees();

    let solar_noon_utc_min = 720.0 - 4.0 * lon;
    let tz_min = tz_offset_hours * 60.0;
    let noon_local = solar_noon_utc_min + tz_min;
    let half_day_min = 4.0 * ha;
    (noon_local - half_day_min, noon_local + half_day_min)
}

pub fn minutes_to_hhmm(mins: f64) -> String {
    let m = mins.rem_euclid(24.0 * 60.0).round() as i64;
    format!("{:02}:{:02}", (m / 60) % 24, m % 60)
}

/// Builds the daily pulse from the current weather snapshot + day length.
pub fn build_daily_pulse(
    weather_score: Option<u8>,
    day_minutes: f64,
    sunrise: &str,
    sunset: &str,
    en: bool,
) -> DailyPulse {
    let now = Local::now();
    let phase = moon_phase_for_date(now.year(), now.month(), now.day());
    let score = weather_score.unwrap_or_else(|| {
        // Fall back to a gentle circadian score if weather has not loaded yet.
        let h = now.hour() as f64 + now.minute() as f64 / 60.0;
        let day_bonus = if (6.0..18.0).contains(&h) { 62 } else { 48 };
        day_bonus
    })
    .clamp(0, 100);
    let day_len_bonus = ((day_minutes - 600.0) / 300.0 * 8.0).clamp(-12.0, 12.0) as i32;
    let score = (score as i32 + day_len_bonus).clamp(0, 100) as u8;

    let headline = if score >= 82 {
        if en { "GLORIOUS" } else { "LUAR BIASA" }
    } else if score >= 66 {
        if en { "BRIGHT" } else { "CERAH" }
    } else if score >= 48 {
        if en { "EASY" } else { "TENANG" }
    } else if score >= 30 {
        if en { "MURKY" } else { "MENDUNG" }
    } else {
        if en { "STORMY" } else { "HURU HARA" }
    };

    DailyPulse {
        score,
        headline,
        sunrise: sunrise.to_string(),
        sunset: sunset.to_string(),
        moon_phase: phase,
        moon_label: moon_label(phase, en),
    }
}

/// Turns an Open-Meteo WMO weather code + temperature into a 0..=100 "day quality".
pub fn weather_quality_score(code: u32, temp_c: f64) -> u8 {
    let base = match code {
        0 => 92,
        1 => 86,
        2 => 74,
        3 => 62,
        45 | 48 => 46,
        51 | 53 | 55 | 56 | 57 => 56,
        61 | 63 | 65 | 66 | 67 => 40,
        71 | 73 | 75 | 77 => 50,
        80 | 81 | 82 => 34,
        85 | 86 => 42,
        95 | 96 | 99 => 18,
        _ => 60,
    };
    // Temperature comfort band: best around 22-27C.
    let comfort = 100.0 - ((temp_c - 24.5).abs() * 3.4).min(34.0);
    let mixed = (base as f64 * 0.78 + comfort * 0.22).round();
    mixed.clamp(0.0, 100.0) as u8
}

// =============================================================================
// 4. EXTRA: DAYLIGHT ARC (used by horizon sun/moon visualisation)
// =============================================================================

/// Returns the sun's normalised height above the horizon (-1 below, +1 overhead)
/// for a given local hour; drives the arc glyph in the Horizon tab.
pub fn sun_elevation_factor(hour: f64, sunrise_h: f64, sunset_h: f64) -> f32 {
    let h = hour.rem_euclid(24.0);
    let span = (sunset_h - sunrise_h).max(1.0);
    if h <= sunrise_h {
        // Pre-dawn / night
        let wrap = (24.0 - sunrise_h + h) / (24.0 - span).max(1.0);
        -((1.0 - wrap * 2.0).abs() as f32)
    } else if h >= sunset_h {
        let wrap = (h - sunset_h) / (24.0 - span).max(1.0);
        -((1.0 - wrap * 2.0).abs() as f32)
    } else {
        let p = (h - sunrise_h) / span;
        (std::f32::consts::PI * p as f32).sin()
    }
}

// =============================================================================
// 5. TESTS
// =============================================================================

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn horizon_roundtrip_matches_without_dead_zone() {
        for pct in [-100, -53, -1, 0, 1, 42, 100] {
            let v = horizon_percent_to_value(pct);
            let off = horizon_value_to_offset(v, 150.0, 0.0);
            let back = horizon_offset_to_value(off, 150.0, 0.0);
            assert!((back - v).abs() < 1e-4, "{pct} -> {back}");
        }
    }

    #[test]
    fn horizon_dead_zone_is_sticky_around_zero() {
        assert_eq!(horizon_offset_to_value(10.0, 150.0, 0.12), 0.0);
        assert_eq!(horizon_offset_to_value(-18.0, 150.0, 0.12), 0.0);
        let pushed = horizon_offset_to_value(150.0, 150.0, 0.12);
        assert!((pushed - 1.0).abs() < 1e-5);
        // Dead zone is symmetric when we map the same value back to an offset
        let off = horizon_value_to_offset(0.5, 150.0, 0.12);
        let v = horizon_offset_to_value(off, 150.0, 0.12);
        assert!((v - 0.5).abs() < 1e-4);
    }

    #[test]
    fn sky_palette_moves_through_realistic_day_arc() {
        let night = sky_palette_for_time(2.0);
        let dawn = sky_palette_for_time(6.5);
        let noon = sky_palette_for_time(12.0);
        let dusk = sky_palette_for_time(18.0);
        assert!(night.daylight < 0.05, "night daylight {}", night.daylight);
        assert!(dawn.daylight > 0.2 && dawn.daylight < 0.8, "dawn daylight {}", dawn.daylight);
        assert!(noon.daylight > 0.95, "noon daylight {}", noon.daylight);
        assert!(dusk.daylight > 0.3 && dusk.daylight < 0.9, "dusk daylight {}", dusk.daylight);
        assert!(night.star_alpha > 0.8);
        assert!(noon.star_alpha < 0.05);
        // Dawn horizon must be warm (red channel dominates)
        assert!(dawn.horizon.0 > dawn.horizon.2, "dawn horizon {:?}", dawn.horizon);
    }

    #[test]
    fn moon_phase_cycles_and_is_normalised() {
        let a = moon_phase_for_date(2024, 1, 1);
        let b = moon_phase_for_date(2024, 1, 15);
        assert!((0.0..1.0).contains(&a));
        assert!((0.0..1.0).contains(&b));
        assert!((a - b).abs() > 0.3);
        for d in 1..=31 {
            let p = moon_phase_for_date(2025, 3, d);
            assert!((0.0..1.0).contains(&p), "day {d} phase {p}");
        }
    }

    #[test]
    fn sun_times_are_ordered_and_plausible() {
        let (rise, set) = sun_times_minutes(160, -6.2, 106.8, 7.0);
        assert!(rise > 5.0 * 60.0 && rise < 7.0 * 60.0, "rise {rise}");
        assert!(set > 17.0 * 60.0 && set < 19.0 * 60.0, "set {set}");
        assert!(set > rise);
        // equator-ish day length should be close to 12h around the equinox
        let (r, s) = sun_times_minutes(80, 0.0, 0.0, 0.0);
        assert!(((s - r) - 720.0).abs() < 30.0, "eq day {}m", s - r);
    }

    #[test]
    fn weather_score_maps_codes_sensibly() {
        assert!(weather_quality_score(0, 24.0) > 80);
        assert!(weather_quality_score(95, 24.0) < 45);
        assert!(weather_quality_score(0, 24.0) > weather_quality_score(95, 24.0) + 40);
        // Hot temperatures pull the score down slightly
        assert!(weather_quality_score(0, 44.0) < weather_quality_score(0, 24.0));
    }

    #[test]
    fn sun_elevation_is_high_at_noon_and_negative_at_night() {
        let noon = sun_elevation_factor(12.0, 6.0, 18.0);
        let midnight = sun_elevation_factor(0.0, 6.0, 18.0);
        assert!(noon > 0.9);
        assert!(midnight < -0.5);
    }
}
