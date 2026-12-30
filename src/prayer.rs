//! Fixed Cairo, Egypt prayer times.
//!
//! The solar calculation follows PrayTime 3.2's `Egypt` method (Hamid
//! Zarrabi-Zadeh, MIT), using Cairo coordinates (30.0444 N, 31.2357 E), Fajr
//! 19.5°, Isha 17.5°, standard Asr, and Maghrib one minute after sunset.
//! `chrono-tz` supplies Africa/Cairo's date-aware EET/EEST rules. The result is
//! a local estimate, not an official mosque timetable; verify local congregation
//! times when they differ. Reference values and the source URL are in README.md.

use chrono::{DateTime, Datelike, Duration, NaiveDate, Offset, TimeZone, Timelike, Utc};
use chrono_tz::{Africa::Cairo, Tz};
use serde::{Deserialize, Serialize};

pub const CAIRO_LATITUDE: f64 = 30.0444;
pub const CAIRO_LONGITUDE: f64 = 31.2357;
pub const PRAYER_CALCULATION_SOURCE: &str =
    "PrayTime 3.2 Egypt method + Africa/Cairo timezone (local estimate)";
pub const PRAYER_REFERENCE_SOURCE: &str =
    "https://praytimes.org/manual (PrayTime 3.2, method Egypt)";

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PrayerRegion {
    pub name: String,
    pub lat: f64,
    pub lon: f64,
    pub tz_offset: f64,
    pub tz_label: String,
}

#[derive(Clone, Debug)]
pub struct PrayerSchedule {
    pub city: String,
    pub tz_label: String,
    /// (Name, HH:MM, minutes from local midnight), including Imsak for the
    /// existing prayer page. Alerts use only the five obligatory prayers.
    pub prayers: Vec<(String, String, u32)>,
    pub next_prayer_name: String,
    pub next_prayer_time: String,
    pub countdown_str: String,
    pub date: String,
    pub next_date: String,
    pub source: String,
    pub valid: bool,
}

pub fn cairo_region() -> PrayerRegion {
    PrayerRegion {
        name: "Cairo, Egypt".to_string(),
        lat: CAIRO_LATITUDE,
        lon: CAIRO_LONGITUDE,
        tz_offset: 2.0,
        tz_label: "EET/EEST".to_string(),
    }
}

/// Kept for compatibility with the old settings model. Location and saved
/// Indonesian region values are deliberately ignored: Cairo is fixed.
pub fn resolve_region_from_state(
    _selected_city: &str,
    _lat_opt: Option<f64>,
    _lon_opt: Option<f64>,
    _tz_offset_opt: Option<f64>,
    _tz_label_opt: Option<&str>,
) -> PrayerRegion {
    cairo_region()
}

pub fn search_regions_local(query: &str) -> Vec<PrayerRegion> {
    let q = query.trim().to_lowercase();
    if q.is_empty()
        || q.contains("cairo")
        || q.contains("egypt")
        || q.contains("القاهرة")
        || q.contains("مصر")
    {
        vec![cairo_region()]
    } else {
        Vec::new()
    }
}

/// No network lookup is needed or permitted for a fixed-city timetable.
pub fn search_regions_online(_query: &str) -> Vec<PrayerRegion> {
    Vec::new()
}

pub fn calculate_prayer_schedule(_city_name: &str) -> PrayerSchedule {
    calculate_prayer_schedule_for_region(&cairo_region())
}

pub fn calculate_prayer_schedule_for_region(_region: &PrayerRegion) -> PrayerSchedule {
    calculate_prayer_schedule_at(Utc::now())
}

pub fn current_cairo_date() -> String {
    Utc::now().with_timezone(&Cairo).format("%Y-%m-%d").to_string()
}

pub fn current_cairo_minutes() -> u32 {
    let now = Utc::now().with_timezone(&Cairo);
    now.hour() * 60 + now.minute()
}

/// Deterministic entry point used by tests and by the daily ticker.
pub fn calculate_prayer_schedule_at(now_utc: DateTime<Utc>) -> PrayerSchedule {
    let now = now_utc.with_timezone(&Cairo);
    let today = now.date_naive();
    let tomorrow = today + Duration::days(1);
    let Some(today_entries) = entries_for_date(today) else {
        return invalid_schedule(now, today);
    };
    let Some(tomorrow_entries) = entries_for_date(tomorrow) else {
        return invalid_schedule(now, today);
    };
    let now_seconds = now.hour() * 3600 + now.minute() * 60 + now.second();

    let next = today_entries
        .iter()
        .find(|entry| is_obligatory(&entry.0) && entry.2 * 60 > now_seconds)
        .cloned()
        .map(|entry| (entry, today));
    let (next_entry, next_date) = if let Some((entry, date)) = next {
        (entry, date)
    } else if let Some(entry) = tomorrow_entries
        .iter()
        .find(|entry| is_obligatory(&entry.0))
    {
        (entry.clone(), tomorrow)
    } else {
        return invalid_schedule(now, today);
    };

    // Convert the selected local prayer minute to a duration from the current
    // local minute. This also handles the tomorrow branch without a fixed UTC
    // offset or a DST assumption.
    let target_minutes = if next_date == today {
        next_entry.2 as i64
    } else {
        24 * 60 + next_entry.2 as i64
    };
    let now_minutes = now.hour() as i64 * 60 + now.minute() as i64;
    let remaining = (target_minutes - now_minutes).max(0) * 60;
    let rh = remaining / 3600;
    let rm = (remaining % 3600) / 60;
    let rs = remaining % 60;
    PrayerSchedule {
        city: cairo_region().name,
        tz_label: timezone_label(now),
        prayers: today_entries,
        next_prayer_name: next_entry.0,
        next_prayer_time: next_entry.1,
        countdown_str: format!("-{rh:02}:{rm:02}:{rs:02}"),
        date: today.format("%Y-%m-%d").to_string(),
        next_date: next_date.format("%Y-%m-%d").to_string(),
        source: PRAYER_CALCULATION_SOURCE.to_string(),
        valid: true,
    }
}

fn invalid_schedule(now: DateTime<Tz>, today: NaiveDate) -> PrayerSchedule {
    PrayerSchedule {
        city: cairo_region().name,
        tz_label: timezone_label(now),
        prayers: Vec::new(),
        next_prayer_name: String::new(),
        next_prayer_time: "--:--".to_string(),
        countdown_str: String::new(),
        date: today.format("%Y-%m-%d").to_string(),
        next_date: String::new(),
        source: PRAYER_CALCULATION_SOURCE.to_string(),
        valid: false,
    }
}

fn is_obligatory(name: &str) -> bool {
    matches!(name, "Subuh" | "Dzuhur" | "Ashar" | "Maghrib" | "Isya")
}

fn mod_f64(value: f64, modulus: f64) -> f64 {
    ((value % modulus) + modulus) % modulus
}

fn sin_degrees(value: f64) -> f64 {
    value.to_radians().sin()
}

fn cos_degrees(value: f64) -> f64 {
    value.to_radians().cos()
}

fn tan_degrees(value: f64) -> f64 {
    value.to_radians().tan()
}

fn asin_degrees(value: f64) -> f64 {
    value.asin().to_degrees()
}

fn acos_degrees(value: f64) -> f64 {
    value.acos().to_degrees()
}

fn atan2_degrees(y: f64, x: f64) -> f64 {
    y.atan2(x).to_degrees()
}

fn arccot_degrees(value: f64) -> f64 {
    (1.0 / value).atan().to_degrees()
}

struct SunPosition {
    declination: f64,
    equation: f64,
}

/// Port of PrayTime 3.2's solar equations. `time` is the iterative prayer-time
/// estimate in hours, and `utc_midnight` is Date.UTC for the local calendar date.
fn sun_position(utc_midnight: DateTime<Utc>, time: f64) -> SunPosition {
    let d = utc_midnight.timestamp() as f64 / 86_400.0 - 10_957.5 + time / 24.0
        - CAIRO_LONGITUDE / 360.0;
    let g = mod_f64(357.529 + 0.98560028 * d, 360.0);
    let q = mod_f64(280.459 + 0.98564736 * d, 360.0);
    let l = mod_f64(
        q + 1.915 * sin_degrees(g) + 0.020 * sin_degrees(2.0 * g),
        360.0,
    );
    let e = 23.439 - 0.00000036 * d;
    let ra = mod_f64(
        atan2_degrees(cos_degrees(e) * sin_degrees(l), cos_degrees(l)) / 15.0,
        24.0,
    );
    SunPosition {
        declination: asin_degrees(sin_degrees(e) * sin_degrees(l)),
        equation: q / 15.0 - ra,
    }
}

fn mid_day(utc_midnight: DateTime<Utc>, time: f64) -> f64 {
    mod_f64(12.0 - sun_position(utc_midnight, time).equation, 24.0)
}

fn angle_time(
    utc_midnight: DateTime<Utc>,
    angle: f64,
    time: f64,
    direction: f64,
) -> f64 {
    let declination = sun_position(utc_midnight, time).declination;
    let latitude = CAIRO_LATITUDE;
    let numerator = -sin_degrees(angle)
        - sin_degrees(latitude) * sin_degrees(declination);
    let denominator = cos_degrees(latitude) * cos_degrees(declination);
    let ratio = numerator / denominator;
    if !ratio.is_finite() || !(-1.0..=1.0).contains(&ratio) {
        return f64::NAN;
    }
    mid_day(utc_midnight, time) + acos_degrees(ratio) / 15.0 * direction
}

fn asr_angle(utc_midnight: DateTime<Utc>, time: f64) -> f64 {
    let declination = sun_position(utc_midnight, time).declination;
    -arccot_degrees(1.0 + tan_degrees((CAIRO_LATITUDE - declination).abs()))
}

/// Convert PrayTime's UTC-based hour estimate to an actual Africa/Cairo local
/// time. Rounding to the nearest minute intentionally matches PrayTime's output.
fn format_local_time(utc_midnight: DateTime<Utc>, hours: f64) -> Option<(String, u32)> {
    if !hours.is_finite() {
        return None;
    }
    let shifted = hours - CAIRO_LONGITUDE / 15.0;
    let timestamp_ms = utc_midnight.timestamp_millis() as f64 + (shifted * 3_600_000.0).floor();
    let rounded_ms = (timestamp_ms / 60_000.0).round() * 60_000.0;
    if !rounded_ms.is_finite() || rounded_ms < i64::MIN as f64 || rounded_ms > i64::MAX as f64 {
        return None;
    }
    let utc = Utc.timestamp_millis_opt(rounded_ms as i64).single()?;
    let local = utc.with_timezone(&Cairo);
    let minutes = local.hour() * 60 + local.minute();
    Some((local.format("%H:%M").to_string(), minutes))
}

fn adjust_high_latitude(time: f64, base: f64, night: f64, direction: f64) -> f64 {
    // PrayTime's default Cairo-safe high-latitude fallback is NightMiddle.
    let portion = night * 0.5;
    let difference = (time - base) * direction;
    if !time.is_finite() || difference > portion {
        base + portion * direction
    } else {
        time
    }
}

/// Public read-only access for alert scheduling, including tomorrow's prayers
/// when a lead time crosses local midnight.
pub fn prayer_entries_for_date(date: NaiveDate) -> Option<Vec<(String, String, u32)>> {
    entries_for_date(date)
}

fn entries_for_date(date: NaiveDate) -> Option<Vec<(String, String, u32)>> {
    let utc_midnight = date.and_hms_opt(0, 0, 0)?.and_utc();
    // PrayTime's initial estimates: Fajr, sunrise, Dhuhr, Asr, sunset,
    // Maghrib, Isha. Each processTimes field uses the previous iteration's
    // values, just as in the reference implementation.
    let initial = [5.0, 6.0, 12.0, 13.0, 18.0, 18.0, 24.0];
    let fajr = angle_time(utc_midnight, 19.5, initial[0], -1.0);
    let sunrise = angle_time(utc_midnight, 0.833, initial[1], -1.0);
    let dhuhr = mid_day(utc_midnight, initial[2]);
    let asr = angle_time(utc_midnight, asr_angle(utc_midnight, initial[3]), initial[3], 1.0);
    let sunset = angle_time(utc_midnight, 0.833, initial[4], 1.0);
    let isha = angle_time(utc_midnight, 17.5, initial[6], 1.0);
    if [fajr, sunrise, dhuhr, asr, sunset, isha]
        .iter()
        .any(|value| !value.is_finite())
    {
        return None;
    }
    let night = 24.0 + sunrise - sunset;
    let fajr = adjust_high_latitude(fajr, sunrise, night, -1.0);
    let isha = adjust_high_latitude(isha, sunset, night, 1.0);
    // PrayTime's Egypt defaults use one minute after sunset for Maghrib.
    let maghrib = sunset + 1.0 / 60.0;
    let imsak = fajr - 10.0 / 60.0;

    let raw = [
        ("Imsak", imsak),
        ("Subuh", fajr),
        ("Dzuhur", dhuhr),
        ("Ashar", asr),
        ("Maghrib", maghrib),
        ("Isya", isha),
    ];
    let mut result = Vec::with_capacity(raw.len());
    for (name, hours) in raw {
        let (formatted, minutes) = format_local_time(utc_midnight, hours)?;
        result.push((name.to_string(), formatted, minutes));
    }
    Some(result)
}

fn timezone_label(now: DateTime<Tz>) -> String {
    let offset = now.offset().fix().local_minus_utc() / 3600;
    if offset >= 3 {
        "EEST (UTC+3)".to_string()
    } else {
        "EET (UTC+2)".to_string()
    }
}

/// Shared clock formatter for the compact island, prayer page, alarms and
/// notification timestamps. The 24-hour representation remains available.
pub fn format_clock_hhmm(hhmm: &str, use_24_hour: bool) -> String {
    let mut pieces = hhmm.split(':');
    let (Some(hour), Some(minute)) = (pieces.next(), pieces.next()) else {
        return hhmm.to_string();
    };
    let (Ok(hour), Ok(minute)) = (hour.parse::<u32>(), minute.parse::<u32>()) else {
        return hhmm.to_string();
    };
    if hour > 23 || minute > 59 {
        return hhmm.to_string();
    }
    if use_24_hour {
        return format!("{hour:02}:{minute:02}");
    }
    let suffix = if hour < 12 { "AM" } else { "PM" };
    let hour12 = match hour % 12 {
        0 => 12,
        value => value,
    };
    format!("{hour12:02}:{minute:02} {suffix}")
}

pub fn format_prayer_time(hhmm: &str, use_24_hour: bool) -> String {
    format_clock_hhmm(hhmm, use_24_hour)
}

pub fn current_cairo_clock(use_24_hour: bool) -> String {
    let now = Utc::now().with_timezone(&Cairo);
    format_clock_hhmm(&now.format("%H:%M").to_string(), use_24_hour)
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::NaiveDate;

    fn at(date: &str, hour: u32, minute: u32) -> DateTime<Utc> {
        let date = NaiveDate::parse_from_str(date, "%Y-%m-%d").unwrap();
        Cairo
            .from_local_datetime(&date.and_hms_opt(hour, minute, 0).unwrap())
            .single()
            .unwrap()
            .with_timezone(&Utc)
    }

    fn minutes(schedule: &PrayerSchedule, name: &str) -> u32 {
        schedule
            .prayers
            .iter()
            .find(|entry| entry.0 == name)
            .map(|entry| entry.2)
            .unwrap()
    }

    #[test]
    fn clock_format_handles_midnight_noon_and_24_hour() {
        assert_eq!(format_clock_hhmm("00:05", false), "12:05 AM");
        assert_eq!(format_clock_hhmm("12:00", false), "12:00 PM");
        assert_eq!(format_clock_hhmm("23:59", false), "11:59 PM");
        assert_eq!(format_clock_hhmm("00:05", true), "00:05");
    }

    #[test]
    fn cairo_schedule_changes_date_and_uses_dst_aware_offset() {
        let winter = calculate_prayer_schedule_at(at("2026-01-15", 12, 0));
        let summer = calculate_prayer_schedule_at(at("2026-07-15", 12, 0));
        assert!(winter.valid && summer.valid);
        assert_eq!(winter.city, "Cairo, Egypt");
        assert!(winter.tz_label.contains("UTC+2"));
        assert!(summer.tz_label.contains("UTC+3"));
        assert_ne!(winter.prayers, summer.prayers);
        assert_eq!(winter.date, "2026-01-15");
    }

    #[test]
    fn next_prayer_rolls_to_tomorrow_after_isha() {
        let schedule = calculate_prayer_schedule_at(at("2026-01-15", 23, 59));
        assert!(schedule.valid);
        assert_eq!(schedule.next_prayer_name, "Subuh");
        assert_eq!(schedule.next_date, "2026-01-16");
    }

    #[test]
    fn fixed_region_ignores_legacy_device_location() {
        let region = resolve_region_from_state("Jakarta", Some(-6.2), Some(106.8), Some(7.0), Some("WIB"));
        assert_eq!(region.name, "Cairo, Egypt");
        assert_eq!(region.lat, CAIRO_LATITUDE);
    }

    #[test]
    fn praytime_egypt_reference_dates_match_within_one_minute() {
        // Reference output generated with PrayTime 3.2.0, method Egypt,
        // location [30.0444, 31.2357], timezone Africa/Cairo:
        // 2026-01-15: 05:21 12:04 14:58 17:18 18:39
        // 2026-07-15: 04:21 13:01 16:37 19:59 21:29
        // 2026-12-30: 05:18 11:58 14:46 17:06 18:28
        for (date, expected) in [
            ("2026-01-15", [321, 724, 898, 1038, 1119]),
            ("2026-07-15", [261, 781, 997, 1199, 1289]),
            ("2026-12-30", [318, 718, 886, 1026, 1108]),
        ] {
            let schedule = calculate_prayer_schedule_at(at(date, 12, 0));
            assert!(schedule.valid, "{date}");
            for (name, reference) in ["Subuh", "Dzuhur", "Ashar", "Maghrib", "Isya"]
                .into_iter()
                .zip(expected)
            {
                let actual = minutes(&schedule, name) as i32;
                assert!(
                    (actual - reference).abs() <= 1,
                    "{date} {name}: got {actual}, PrayTime reference {reference}"
                );
            }
        }
    }
}
