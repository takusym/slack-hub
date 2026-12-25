//! The local time zone: its name, and the local clock.
//!
//! `Intl.DateTimeFormat().resolvedOptions().timeZone` is the zone as bun
//! names it. bun reads TZ when it starts and gives ICU's canonical name
//! (`Asia/Calcutta` → `Asia/Kolkata`, `Etc/UTC` → `UTC`), or, without TZ, the
//! zone ICU finds for the system. rs/src/tznames.rs holds bun's answer for
//! every name it was asked about (rs/tz.gen.mjs); anything else is handed
//! back. bun on macOS answers from Apple's ICU, which keeps the older names
//! (`Asia/Calcutta`, `Europe/Kiev`) and knows no `EST5EDT`: there the table
//! is rs/src/tznames_macos.rs, recorded on a Mac.
//!
//! Without TZ, ICU on Linux and macOS names the system's zone after the path
//! /etc/localtime leads to ([`unix_system_zone`]); on Linux, with no
//! /etc/localtime at all, the C library's zone is UTC and so is ICU's. bun
//! on Windows brings the ICU it brings on Linux (bun.exe embeds the same
//! icudt78l), so TZ is named from rs/src/tznames.rs there too. Without TZ,
//! ICU asks Windows for its time zone and the user's home region and maps the
//! two with its windowsZones table: rs/src/winzones.rs, which
//! [`windows_zone`] reads as ICU does.
//!
//! `new Date(ms)`'s local getters (`getFullYear`, `getHours`, …) and every
//! zone's wall clock (`Intl.DateTimeFormat` with a `timeZone`) come from
//! the time zone data the runtime carries: bun's own ICU's on Linux and
//! Windows, the system's ICU's on macOS. This binary carries the tz
//! database too (jiff's bundled copy), of another edition. Where a country
//! changed its clocks between the two, they read a stretch of time
//! differently: [`READ_DIFFERENTLY`] lists every such stretch, found by
//! comparing every zone with bun (`every_zone_is_read_as_bun_reads_it`,
//! rs/clock.mjs), and [`vouch`] hands back any moment in one. So on
//! Linux and Windows the local clock is jiff's, in the zone bun names. On
//! macOS it is chrono's local zone, which reads the system's own data (the
//! edition Apple's ICU reads too), where it is the zone bun uses
//! ([`check_local_clock`]); what is read there by a zone's name (the quiet
//! hours line, the schedule gate) is jiff's, and answered only on a Mac whose
//! edition of the data was compared ([`MACOS_EDITIONS_COMPARED`]).

use crate::config::{Config, HandBack};
#[cfg(target_os = "macos")]
use crate::tznames_macos::LOCAL_ZONE;
#[cfg(not(target_os = "macos"))]
use crate::tznames::LOCAL_ZONE;
#[cfg(any(test, windows))]
use crate::winzones::WINDOWS_ZONES;
#[cfg(target_os = "macos")]
use chrono::{Datelike, TimeZone, Timelike};

fn canonical(name: &str) -> Option<&'static str> {
    canonical_in(&LOCAL_ZONE, name)
}

fn canonical_in(table: &[(&str, &'static str)], name: &str) -> Option<&'static str> {
    let at = table.binary_search_by(|(n, _)| (*n).cmp(name)).ok()?;
    Some(table[at].1)
}

/// The local zone's name, as the TypeScript's `Intl` gives it.
pub fn local_zone(cfg: &Config) -> Result<&'static str, HandBack> {
    if cfg.start_env.get("TZDIR").is_some() {
        return Err(HandBack);
    }
    let start = cfg.start_env.get("TZ");
    // TZ from a dotenv file is set while bun runs, which bun reads otherwise.
    if cfg.env.get("TZ") != start {
        return Err(HandBack);
    }
    match start {
        Some(tz) => canonical(tz).ok_or(HandBack),
        None => system_zone(),
    }
}

/// The zone bun's ICU finds without TZ, as bun names it.
fn system_zone() -> Result<&'static str, HandBack> {
    #[cfg(windows)]
    let name = win::system_zone().ok_or(HandBack)?;
    #[cfg(not(windows))]
    let name = unix_system_zone(std::path::Path::new("/etc/localtime"))?;
    canonical(&name).ok_or(HandBack)
}

/// ICU's uprv_tzname without TZ, on Linux and macOS: the path /etc/localtime
/// leads to, with every link followed (`realpath`), names the zone after its
/// `/zoneinfo/` (`/usr/share/zoneinfo/Asia/Tokyo`; on macOS
/// `/private/var/db/timezone/tz/2026e.1.0/zoneinfo/Asia/Tokyo`). On Linux,
/// with no /etc/localtime at all, the C library's zone is `UTC`, and that is
/// the name ICU falls back to. Not taken: an /etc/localtime that is a file
/// of its own (ICU then looks for a zone file with the same bytes), a path
/// that names `/zoneinfo/` twice, and a zone in the `posix/` and `right/`
/// trees, whose prefix ICU cuts off.
#[cfg(not(windows))]
fn unix_system_zone(localtime: &std::path::Path) -> Result<String, HandBack> {
    match std::fs::symlink_metadata(localtime) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound && cfg!(target_os = "linux") => return Ok("UTC".into()),
        Err(_) => return Err(HandBack),
        Ok(meta) if !meta.file_type().is_symlink() => return Err(HandBack),
        Ok(_) => {}
    }
    let real = std::fs::canonicalize(localtime).map_err(|_| HandBack)?;
    zone_after_zoneinfo(real.to_str().ok_or(HandBack)?)
}

/// The zone a zone file's path names: what follows its one `/zoneinfo/`.
#[cfg(any(test, not(windows)))]
fn zone_after_zoneinfo(real: &str) -> Result<String, HandBack> {
    let mut parts = real.split("/zoneinfo/");
    let (Some(_), Some(name), None) = (parts.next(), parts.next(), parts.next()) else {
        return Err(HandBack);
    };
    if name.is_empty() || name.starts_with("posix/") || name.starts_with("right/") || !is_valid_olson_id(name) {
        return Err(HandBack);
    }
    Ok(name.to_string())
}

/// ICU's isValidOlsonID: no digits but at most two at the end (`Etc/GMT+10`),
/// and no comma; or one of the four zones of the United States named by
/// their rule. ICU looks elsewhere for any other name.
#[cfg(any(test, not(windows)))]
fn is_valid_olson_id(id: &str) -> bool {
    let b = id.as_bytes();
    let mut i = b.iter().take_while(|c| !c.is_ascii_digit() && **c != b',').count();
    let max = i + 2;
    while i < b.len() && b[i].is_ascii_digit() && i < max {
        i += 1;
    }
    i == b.len() || ["PST8PDT", "MST7MDT", "CST6CDT", "EST5EDT"].contains(&id)
}

/// What GetDynamicTimeZoneInformation says, as far as ICU reads it.
#[cfg(any(test, windows))]
struct WindowsZoneInfo<'a> {
    /// `TimeZoneKeyName`: the zone's registry key (`Tokyo Standard Time`);
    /// empty over some remote desktop sessions.
    key: &'a str,
    /// `Bias`: minutes west of UTC (UTC+09:00 is -540).
    bias: i32,
    /// `DynamicDaylightTimeDisabled`.
    dst_disabled: bool,
    /// `StandardDate` and `DaylightDate`, the SYSTEMTIMEs of the changes.
    standard_date: [u16; 8],
    daylight_date: [u16; 8],
}

/// ICU's uprv_detectWindowsTimeZone (icu4c/source/common/wintz.cpp, ICU 78):
/// the zone Windows' time zone is to ICU, for a user whose home region
/// (GetUserGeoID's ISO 3166 code) is `region`. `None` where ICU finds none,
/// or would search the registry for the zone's localized name.
#[cfg(any(test, windows))]
fn windows_zone(info: &WindowsZoneInfo, region: Option<&str>) -> Option<String> {
    // Daylight saving time turned off in the Control Panel, as the Control
    // Panel tells: a fixed offset, when it is whole hours.
    let no_dates = info.standard_date == [0; 8];
    let off = if info.key.is_empty() { !no_dates } else { no_dates };
    if info.dst_disabled && info.standard_date == info.daylight_date && off {
        if info.bias == 0 {
            return Some("Etc/UTC".into());
        }
        if info.bias % 60 == 0 {
            // Bias has the sign Etc/GMT names have: UTC+03:00 is Etc/GMT-3.
            return Some(format!("Etc/GMT{:+}", info.bias / 60));
        }
    }
    if info.key.is_empty() {
        return None;
    }
    windows_zone_in(&WINDOWS_ZONES, info.key, region).map(str::to_string)
}

/// windowsZones' first zone for the key in `region`, or for `001` (anywhere
/// else). Keys are matched exactly, as ICU looks up a resource.
#[cfg(any(test, windows))]
fn windows_zone_in(table: &[(&str, &str, &'static str)], key: &str, region: Option<&str>) -> Option<&'static str> {
    let row = |region: &str| table.binary_search_by(|(k, r, _)| (*k, *r).cmp(&(key, region))).ok().map(|at| table[at].2);
    region.and_then(row).or_else(|| row("001"))
}

/// The Win32 calls ICU makes for the system's zone, from kernel32.
#[cfg(windows)]
mod win {
    #[repr(C)]
    struct DynamicTimeZoneInformation {
        bias: i32,
        standard_name: [u16; 32],
        standard_date: [u16; 8],
        standard_bias: i32,
        daylight_name: [u16; 32],
        daylight_date: [u16; 8],
        daylight_bias: i32,
        time_zone_key_name: [u16; 128],
        dynamic_daylight_time_disabled: u8,
    }

    const TIME_ZONE_ID_INVALID: u32 = u32::MAX;
    const GEOCLASS_NATION: u32 = 16;
    const GEO_ISO2: u32 = 4;

    #[link(name = "kernel32")]
    extern "system" {
        fn GetDynamicTimeZoneInformation(info: *mut DynamicTimeZoneInformation) -> u32;
        fn GetUserGeoID(geo_class: u32) -> i32;
        fn GetGeoInfoW(location: i32, geo_type: u32, data: *mut u16, len: i32, lang: u16) -> i32;
    }

    /// A NUL-terminated UTF-16 string (all of it without a NUL).
    fn until_nul(units: &[u16]) -> Option<String> {
        let end = units.iter().position(|&u| u == 0).unwrap_or(units.len());
        String::from_utf16(&units[..end]).ok()
    }

    /// The system's zone as bun's ICU finds it: [`super::windows_zone`] of
    /// what Windows says.
    pub fn system_zone() -> Option<String> {
        // SAFETY: all zeros is a valid DYNAMIC_TIME_ZONE_INFORMATION (ICU
        // starts from one too), and the call writes no more than the struct.
        let mut info: DynamicTimeZoneInformation = unsafe { std::mem::zeroed() };
        if unsafe { GetDynamicTimeZoneInformation(&mut info) } == TIME_ZONE_ID_INVALID {
            return None;
        }
        let key = until_nul(&info.time_zone_key_name)?;
        let mut iso2 = [0u16; 3];
        // SAFETY: the buffer has the 3 code units the call is told of.
        let n = unsafe { GetGeoInfoW(GetUserGeoID(GEOCLASS_NATION), GEO_ISO2, iso2.as_mut_ptr(), 3, 0) };
        let region = if n != 0 { until_nul(&iso2) } else { None };
        let zone = super::WindowsZoneInfo {
            key: &key,
            bias: info.bias,
            dst_disabled: info.dynamic_daylight_time_disabled != 0,
            standard_date: info.standard_date,
            daylight_date: info.daylight_date,
        };
        super::windows_zone(&zone, region.as_deref())
    }
}

/// A zone of jiff's tz database by bun's name for it. Whether bun reads a
/// moment in it as jiff does is [`vouch`]'s to say.
fn jiff_zone(name: &str) -> Result<jiff::tz::TimeZone, HandBack> {
    jiff::tz::TimeZone::get(name).map_err(|_| HandBack)
}

/// The local zone as `Date` uses it, by bun's name for it and as jiff knows
/// it; `HandBack` for one this binary cannot name.
pub fn local_tz(cfg: &Config) -> Result<(&'static str, jiff::tz::TimeZone), HandBack> {
    let name = local_zone(cfg)?;
    Ok((name, jiff_zone(name)?))
}

/// Away from macOS, the zone the local clock is read in: TZ as this process
/// has it (which [`check_local_clock`] has found to be the TZ bun reads), else
/// the system's. Looked up once.
#[cfg(not(target_os = "macos"))]
fn process_tz() -> Result<&'static (&'static str, jiff::tz::TimeZone), HandBack> {
    static ZONE: std::sync::OnceLock<Option<(&'static str, jiff::tz::TimeZone)>> = std::sync::OnceLock::new();
    ZONE.get_or_init(|| {
        let name = match std::env::var("TZ") {
            Ok(tz) => canonical(&tz)?,
            Err(std::env::VarError::NotPresent) => system_zone().ok()?,
            Err(std::env::VarError::NotUnicode(_)) => return None,
        };
        Some((name, jiff_zone(name).ok()?))
    })
    .as_ref()
    .ok_or(HandBack)
}

// ───────────── where bun's zone data is not this binary's ─────────────

/// One stretch of time in which bun reads a zone differently from jiff's
/// tz database: the zone, from and until (RFC 3339).
pub type Listed = (&'static str, &'static str, &'static str);

/// What differs between bun 1.4.0's ICU (78.3, the data inside it, on Linux
/// and Windows alike) and jiff's tzdb 2026f (`jiff-tzdb` 1.0.0), from 1970 to
/// 2099, as `every_zone_is_read_as_bun_reads_it` found on Linux. The same as
/// snomiao/qqdocs measured with bun 1.4.5.
#[cfg(any(test, not(target_os = "macos")))]
pub const READ_DIFFERENTLY_ICU: &[Listed] = &[
    // Morocco, from September 2026 on: bun an hour ahead.
    ("Africa/Casablanca", "2026-09-20T01:00:00Z", "2099-12-31T10:05:09Z"),
    ("Africa/El_Aaiun", "2026-09-20T01:00:00Z", "2099-12-31T10:05:09Z"),
    // Colombia: the day in May 1992 on which summer time began.
    ("America/Bogota", "1992-05-02T05:00:00Z", "1992-05-02T13:52:59Z"),
    // Western Canada: every winter from November 2026 on. jiff's data keeps
    // these zones on summer time, bun's does not.
    ("America/Edmonton", "2026-11-01T08:00:00Z", "2099-12-31T10:05:09Z"),
    ("America/Inuvik", "2026-11-01T08:00:00Z", "2099-12-31T10:05:09Z"),
    ("America/Rainy_River", "2026-11-01T07:00:00Z", "2099-12-31T10:05:09Z"),
    ("America/Vancouver", "2026-11-01T09:00:00Z", "2099-12-31T10:05:09Z"),
    ("America/Winnipeg", "2026-11-01T07:00:00Z", "2099-12-31T10:05:09Z"),
    ("America/Yellowknife", "2026-11-01T08:00:00Z", "2099-12-31T10:05:09Z"),
    ("Canada/Central", "2026-11-01T07:00:00Z", "2099-12-31T10:05:09Z"),
    ("Canada/Mountain", "2026-11-01T08:00:00Z", "2099-12-31T10:05:09Z"),
    ("Canada/Pacific", "2026-11-01T09:00:00Z", "2099-12-31T10:05:09Z"),
    // Cuba: the winter of 2026, an hour apart as well.
    ("America/Havana", "2026-11-01T15:19:55Z", "2027-03-13T00:31:27Z"),
    ("Cuba", "2026-11-01T15:19:55Z", "2027-03-13T00:31:27Z"),
    // Iran: an hour of one night in May 1979.
    ("Asia/Tehran", "1979-05-25T20:30:00Z", "1979-05-25T21:30:01Z"),
    ("Iran", "1979-05-25T20:30:00Z", "1979-05-25T21:30:01Z"),
];

/// The same for macOS, where bun reads the system's ICU and the system's
/// edition of its data: what differs from tzdb 2026f in the editions of
/// [`MACOS_EDITIONS_COMPARED`] (snomiao/qqdocs's and onenote-cli's
/// measurements on macOS 27, bun 1.4.4 and 1.4.5, where how far apart the
/// two are was not recorded; `every_zone_is_read_as_bun_reads_it` runs on the
/// Mac of CI and fails on anything else).
#[cfg(any(test, target_os = "macos"))]
pub const READ_DIFFERENTLY_MACOS: &[Listed] = &[
    // Cuba: the winter of 2026, as on Linux.
    ("America/Havana", "2026-11-01T15:19:55Z", "2027-03-13T00:31:27Z"),
    ("Cuba", "2026-11-01T15:19:55Z", "2027-03-13T00:31:27Z"),
    // The four zones of the United States named by their rule: macOS's ICU
    // does not know them and shows UTC, every time.
    ("CST6CDT", "1970-01-01T03:00:17Z", "2099-12-31T10:05:09Z"),
    ("EST5EDT", "1970-01-01T03:00:17Z", "2099-12-31T10:05:09Z"),
    ("MST7MDT", "1970-01-01T03:00:17Z", "2099-12-31T10:05:09Z"),
    ("PST8PDT", "1970-01-01T03:00:17Z", "2099-12-31T10:05:09Z"),
];

/// The stretches of this platform's bun.
#[cfg(not(target_os = "macos"))]
const READ_DIFFERENTLY: &[Listed] = READ_DIFFERENTLY_ICU;
#[cfg(target_os = "macos")]
const READ_DIFFERENTLY: &[Listed] = READ_DIFFERENTLY_MACOS;

/// How far the binary stays away from a listed stretch, on both sides: the
/// comparison steps through the years in strides shorter than this.
const MARGIN_MS: i64 = 3 * 86_400_000;

/// The years compared, 1970 to 2099, in ms since 1970. Outside them nothing
/// is known about the two databases.
const COMPARED_MS: std::ops::Range<i64> = 0..4_102_444_800_000;

/// The editions of the time zone data that macOS's own ICU has been
/// compared in. bun on macOS uses the system's ICU (libicucore), which reads
/// the data from /var/db/timezone/icutz: a link to the edition the system
/// has installed (`…/tz/2026e.1.0/icutz`), which macOS moves on by itself.
/// On a Mac whose edition is not listed, what jiff would answer by a zone's
/// name goes back.
#[cfg(target_os = "macos")]
pub const MACOS_EDITIONS_COMPARED: [&str; 2] = ["2026e", "2026f"];

/// The edition of the data in a directory of ICU's time zone files, from
/// the name of the directory it lies in (`…/2026e.1.0/icutz`).
#[cfg(any(target_os = "macos", test))]
fn edition_of(icutz: &std::path::Path) -> Option<String> {
    if !std::fs::metadata(icutz.join("icutz44l.dat")).is_ok_and(|meta| meta.is_file()) {
        return None;
    }
    let version = icutz.parent()?.file_name()?.to_str()?;
    let edition = version.split('.').next()?;
    let (year, letter) = edition.split_at_checked(4)?;
    (year.bytes().all(|b| b.is_ascii_digit()) && letter.len() == 1 && letter.bytes().all(|b| b.is_ascii_lowercase())).then(|| edition.to_string())
}

/// The edition of the time zone data bun reads on this Mac: where
/// /var/db/timezone/icutz leads. (ICU_TIMEZONE_FILES_DIR, which would point
/// ICU elsewhere, is handed back by `Config::load`.)
#[cfg(target_os = "macos")]
fn system_edition() -> Option<String> {
    let target = std::fs::read_link("/var/db/timezone/icutz").ok()?;
    edition_of(&std::path::Path::new("/var/db/timezone").join(target))
}

/// `Ok` when bun reads the moment `ms` in the zone `name` as jiff's data
/// does: inside 1970-2099, away from every stretch of [`READ_DIFFERENTLY`],
/// and on macOS with an edition of the data that was compared.
pub fn vouch(name: &str, ms: i64) -> Result<(), HandBack> {
    if !COMPARED_MS.contains(&ms) {
        return Err(HandBack);
    }
    #[cfg(target_os = "macos")]
    {
        static EDITION: std::sync::OnceLock<Option<String>> = std::sync::OnceLock::new();
        if !EDITION.get_or_init(system_edition).as_deref().is_some_and(|e| MACOS_EDITIONS_COMPARED.contains(&e)) {
            return Err(HandBack);
        }
    }
    if listed_in(READ_DIFFERENTLY, name, ms) {
        return Err(HandBack);
    }
    Ok(())
}

/// Whether `ms` lies in a stretch of `list` for the zone `name`, or within
/// the margin around one.
pub fn listed_in(list: &[Listed], name: &str, ms: i64) -> bool {
    let at = |time: &str| time.parse::<jiff::Timestamp>().map_or(0, jiff::Timestamp::as_millisecond);
    list.iter().any(|(zone, from, until)| *zone == name && (at(from) - MARGIN_MS..at(until) + MARGIN_MS).contains(&ms))
}

/// [`vouch`] for a zone of jiff's: by the name it was asked for, and by the
/// name jiff knows it by.
pub fn vouch_zone(asked: &str, tz: &jiff::tz::TimeZone, ms: i64) -> Result<(), HandBack> {
    vouch(asked, ms)?;
    match tz.iana_name() {
        Some(name) if name != asked => vouch(name, ms),
        _ => Ok(()),
    }
}

/// `Date.now()`.
pub fn now_ms() -> f64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0.0, |d| d.as_millis() as f64)
}

/// What `new Date(ms)`'s local getters give.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LocalTime {
    pub year: i32,
    /// `getMonth()`: 0 is January.
    pub month0: u32,
    pub day: u32,
    /// `getDay()`: 0 is Sunday.
    pub weekday: u32,
    pub hour: u32,
    pub minute: u32,
    pub second: u32,
}

/// `new Date(ms)` in the local time zone; `Ok(None)` for an Invalid Date.
/// Only 1970–2099 is answered: older offsets (local mean time and the like)
/// were not compared. Away from macOS jiff's, in the zone bun names, where
/// [`vouch`] says bun reads it alike; on macOS chrono's local zone, which
/// reads the data Apple's ICU reads.
pub fn local_time(ms: f64) -> Result<Option<LocalTime>, HandBack> {
    if !ms.is_finite() || ms.abs() > 8.64e15 {
        return Ok(None);
    }
    let t = ms.trunc() as i64;
    if !COMPARED_MS.contains(&t) {
        return Err(HandBack);
    }
    #[cfg(not(target_os = "macos"))]
    {
        let (name, tz) = process_tz()?;
        vouch_zone(name, tz, t)?;
        local_time_in(tz, t).map(Some)
    }
    #[cfg(target_os = "macos")]
    {
        let d = chrono::Local.timestamp_millis_opt(t).single().ok_or(HandBack)?;
        Ok(Some(LocalTime {
            year: d.year(),
            month0: d.month0(),
            day: d.day(),
            weekday: d.weekday().num_days_from_sunday(),
            hour: d.hour(),
            minute: d.minute(),
            second: d.second(),
        }))
    }
}

/// `new Date(t)`'s local getters in a zone of jiff's.
#[cfg_attr(target_os = "macos", allow(dead_code))]
fn local_time_in(tz: &jiff::tz::TimeZone, t: i64) -> Result<LocalTime, HandBack> {
    let d = tz.to_datetime(jiff::Timestamp::from_millisecond(t).map_err(|_| HandBack)?);
    Ok(LocalTime {
        year: i32::from(d.year()),
        month0: d.month() as u32 - 1,
        day: d.day() as u32,
        weekday: d.weekday().to_sunday_zero_offset() as u32,
        hour: d.hour() as u32,
        minute: d.minute() as u32,
        second: d.second() as u32,
    })
}

/// The instant a wall-clock time in the local zone is, the wall clock given
/// as the epoch ms it would be in UTC (`new Date(y, m, d, h, mi, s, ms)`).
/// `HandBack` in a gap or a fold, which JavaScriptCore settles its own way.
/// The caller has checked the local clock ([`check_local_clock`]).
pub fn local_wall_ms(wall: i64) -> Result<f64, HandBack> {
    #[cfg(not(target_os = "macos"))]
    {
        let (name, tz) = process_tz()?;
        let ms = wall_ms_in(tz, wall)?;
        vouch_zone(name, tz, ms as i64)?;
        Ok(ms)
    }
    #[cfg(target_os = "macos")]
    {
        let naive = chrono::DateTime::from_timestamp_millis(wall).ok_or(HandBack)?.naive_utc();
        Ok(chrono::Local.from_local_datetime(&naive).single().ok_or(HandBack)?.timestamp_millis() as f64)
    }
}

/// [`local_wall_ms`] in a zone of jiff's.
#[cfg_attr(target_os = "macos", allow(dead_code))]
fn wall_ms_in(tz: &jiff::tz::TimeZone, wall: i64) -> Result<f64, HandBack> {
    let civil = jiff::tz::TimeZone::UTC.to_datetime(jiff::Timestamp::from_millisecond(wall).map_err(|_| HandBack)?);
    Ok(tz.to_ambiguous_timestamp(civil).unambiguous().map_err(|_| HandBack)?.as_millisecond() as f64)
}

/// Whether the local zone bun would use is the one this binary's clock
/// reads. TZ set from a dotenv file reaches bun but not this process, and
/// TZDIR moves the system's files. Away from macOS the clock is jiff's
/// ([`local_time`]), in the zone [`local_zone`] names, so that zone has to
/// be named. On macOS it is chrono's: TZ unset (the system's), `UTC`, or a
/// zone name with a tz database file; bun treats any other TZ (POSIX rules
/// like `EST5EDT`, an unknown name, an empty value) its own way.
pub fn check_local_clock(cfg: &Config) -> Result<(), HandBack> {
    let start = cfg.start_env.get("TZ");
    if cfg.env.get("TZ") != start || cfg.start_env.get("TZDIR").is_some() {
        return Err(HandBack);
    }
    if !cfg!(target_os = "macos") {
        return local_tz(cfg).map(drop);
    }
    let Some(tz) = start else { return Ok(()) };
    if tz == "UTC" {
        return Ok(());
    }
    let name_ok = tz.contains('/')
        && !tz.starts_with('/')
        && !tz.split('/').any(|p| p.is_empty() || p == "." || p == "..")
        && tz.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'/' | b'_' | b'-' | b'+'))
        && tz.as_bytes()[0].is_ascii_uppercase();
    if name_ok && std::path::Path::new("/usr/share/zoneinfo").join(tz).is_file() {
        Ok(())
    } else {
        Err(HandBack)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_as_bun_gives_them() {
        let linux = &crate::tznames::LOCAL_ZONE[..];
        let macos = &crate::tznames_macos::LOCAL_ZONE[..];
        for table in [linux, macos] {
            assert!(table.windows(2).all(|w| w[0].0 < w[1].0));
            assert_eq!(canonical_in(table, "Asia/Tokyo"), Some("Asia/Tokyo"));
            assert_eq!(canonical_in(table, "Etc/UTC"), Some("UTC"));
            assert_eq!(canonical_in(table, "GMT"), Some("UTC"));
            assert_eq!(canonical_in(table, "US/Pacific"), Some("America/Los_Angeles"));
            assert_eq!(canonical_in(table, "asia/tokyo"), None);
            assert_eq!(canonical_in(table, ":Asia/Tokyo"), None);
            assert_eq!(canonical_in(table, ""), None);
        }
        // bun's own ICU gives IANA's names; Apple's keeps CLDR's, and has no
        // POSIX-style zones.
        assert_eq!(canonical_in(linux, "Asia/Calcutta"), Some("Asia/Kolkata"));
        assert_eq!(canonical_in(macos, "Asia/Calcutta"), Some("Asia/Calcutta"));
        assert_eq!(canonical_in(macos, "Asia/Kolkata"), Some("Asia/Calcutta"));
        assert_eq!(canonical_in(linux, "Europe/Kiev"), Some("Europe/Kyiv"));
        assert_eq!(canonical_in(macos, "Europe/Kyiv"), Some("Europe/Kiev"));
        assert_eq!(canonical_in(linux, "EST5EDT"), Some("America/New_York"));
        assert_eq!(canonical_in(macos, "EST5EDT"), None);
        assert_eq!(canonical("Asia/Calcutta"), Some(if cfg!(target_os = "macos") { "Asia/Calcutta" } else { "Asia/Kolkata" }));
    }

    /// TZ is named alike on every platform but macOS, Windows included; and
    /// what the binary cannot vouch for is handed back.
    #[test]
    fn local_zone_from_tz() {
        let zone = |vars: &[(&str, &str)]| local_zone(&Config::for_tests(vars));
        let kolkata = if cfg!(target_os = "macos") { "Asia/Calcutta" } else { "Asia/Kolkata" };
        assert_eq!(zone(&[("TZ", "Asia/Calcutta")]), Ok(kolkata));
        assert_eq!(zone(&[("TZ", "UTC")]), Ok("UTC"));
        assert_eq!(zone(&[("TZ", "")]), Err(HandBack));
        assert_eq!(zone(&[("TZ", "Not/AZone")]), Err(HandBack));
        assert_eq!(zone(&[("TZ", "Asia/Tokyo"), ("TZDIR", "/somewhere")]), Err(HandBack));
        let clock = |vars: &[(&str, &str)]| check_local_clock(&Config::for_tests(vars));
        assert_eq!(clock(&[("TZ", "Asia/Tokyo"), ("TZDIR", "/somewhere")]), Err(HandBack));
        if !cfg!(target_os = "macos") {
            assert_eq!(clock(&[("TZ", "Asia/Tokyo")]), Ok(()));
            assert_eq!(clock(&[("TZ", "Asia/Calcutta")]), Ok(()));
            assert_eq!(clock(&[("TZ", "EST5EDT")]), Ok(()));
            assert_eq!(clock(&[("TZ", "Not/AZone")]), Err(HandBack));
            assert_eq!(clock(&[("TZ", "")]), Err(HandBack));
            // The zone is named; the moments jiff's rules for Morocco read
            // otherwise than ICU's are vouch's to refuse.
            assert_eq!(clock(&[("TZ", "Africa/Casablanca")]), Ok(()));
            assert_eq!(vouch("Africa/Casablanca", 1_768_478_400_000), Ok(()));
            assert_eq!(vouch("Africa/Casablanca", 1_792_891_800_000), Err(HandBack));
        }
    }

    #[test]
    fn the_system_zone_is_named_after_zoneinfo() {
        let name = |path: &str| zone_after_zoneinfo(path);
        assert_eq!(name("/usr/share/zoneinfo/Asia/Tokyo").unwrap(), "Asia/Tokyo");
        assert_eq!(name("/usr/share/zoneinfo/Etc/UTC").unwrap(), "Etc/UTC");
        assert_eq!(name("/usr/share/zoneinfo/Etc/GMT+10").unwrap(), "Etc/GMT+10");
        assert_eq!(name("/usr/share/zoneinfo/EST5EDT").unwrap(), "EST5EDT");
        assert_eq!(name("/private/var/db/timezone/tz/2026e.1.0/zoneinfo/America/New_York").unwrap(), "America/New_York");
        for odd in ["/etc/localtime", "/usr/share/zoneinfo", "/usr/share/zoneinfo/", "/usr/share/zoneinfo/posix/Asia/Tokyo", "/usr/share/zoneinfo/right/UTC", "/a/zoneinfo/b/zoneinfo/UTC", "/usr/share/zoneinfo/Etc/GMT+100", "/usr/share/zoneinfo/AST4ADT", "/usr/share/zoneinfo/a,b"] {
            assert!(name(odd).is_err(), "{odd}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn the_system_zone_is_where_the_link_leads() {
        let root = std::env::temp_dir().join(format!("slack-hub-localtime-{}", std::process::id()));
        let zones = root.join("share/zoneinfo/Asia");
        std::fs::create_dir_all(&zones).unwrap();
        std::fs::write(zones.join("Tokyo"), b"TZif").unwrap();
        let link = |name: &str, to: &std::path::Path| {
            let at = root.join(name);
            std::os::unix::fs::symlink(to, &at).unwrap();
            at
        };
        assert_eq!(unix_system_zone(&link("direct", &zones.join("Tokyo"))).unwrap(), "Asia/Tokyo");
        assert_eq!(unix_system_zone(&link("twice", &root.join("direct"))).unwrap(), "Asia/Tokyo");
        // A file of its own, and a link to nothing.
        std::fs::write(root.join("copy"), b"TZif").unwrap();
        assert_eq!(unix_system_zone(&root.join("copy")), Err(HandBack));
        assert_eq!(unix_system_zone(&link("dangling", &zones.join("Nowhere"))), Err(HandBack));
        // None at all: the C library's UTC on Linux.
        let none = unix_system_zone(&root.join("missing"));
        assert_eq!(none, if cfg!(target_os = "linux") { Ok("UTC".to_string()) } else { Err(HandBack) });
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn the_edition_of_icus_data_is_the_name_of_its_directory() {
        let root = std::env::temp_dir().join(format!("slack-hub-editions-{}", std::process::id()));
        let make = |version: &str, with_data: bool| {
            let icutz = root.join(version).join("icutz");
            std::fs::create_dir_all(&icutz).unwrap();
            if with_data {
                std::fs::write(icutz.join("icutz44l.dat"), b"").unwrap();
            }
            icutz
        };
        assert_eq!(edition_of(&make("2026e.1.0", true)).as_deref(), Some("2026e"));
        assert_eq!(edition_of(&make("2027a", true)).as_deref(), Some("2027a"));
        assert_eq!(edition_of(&make("2026f.1.0", false)), None);
        for odd in ["26e.1.0", "2026.1.0", "2026ee.1.0", "2026E.1.0", "latest"] {
            assert_eq!(edition_of(&make(odd, true)), None, "{odd}");
        }
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn vouch_keeps_away_from_the_stretches() {
        let ms = |t: &str| t.parse::<jiff::Timestamp>().unwrap().as_millisecond();
        assert_eq!(vouch("Asia/Tokyo", -1), Err(HandBack));
        assert_eq!(vouch("Asia/Tokyo", COMPARED_MS.end), Err(HandBack));
        assert!(listed_in(READ_DIFFERENTLY_ICU, "Africa/Casablanca", ms("2026-09-17T01:00:01Z")));
        assert!(!listed_in(READ_DIFFERENTLY_ICU, "Africa/Casablanca", ms("2026-09-17T00:59:59Z")));
        assert!(listed_in(READ_DIFFERENTLY_ICU, "America/Bogota", ms("1992-05-05T13:52:58Z")));
        assert!(!listed_in(READ_DIFFERENTLY_ICU, "America/Bogota", ms("1992-05-05T13:53:00Z")));
        assert!(!listed_in(READ_DIFFERENTLY_ICU, "Asia/Tokyo", ms("2026-12-01T00:00:00Z")));
        assert!(listed_in(READ_DIFFERENTLY_MACOS, "EST5EDT", 0));
        assert!(!listed_in(READ_DIFFERENTLY_MACOS, "America/New_York", 0));
        // Every stretch is read right.
        for (zone, from, until) in READ_DIFFERENTLY_ICU.iter().chain(READ_DIFFERENTLY_MACOS) {
            assert!(jiff::tz::TimeZone::get(zone).is_ok(), "{zone}");
            assert!(ms(from) < ms(until), "{zone}");
        }
        #[cfg(not(target_os = "macos"))]
        {
            assert_eq!(vouch("America/Vancouver", ms("2026-10-01T00:00:00Z")), Ok(()));
            assert_eq!(vouch("America/Vancouver", ms("2026-11-01T00:00:00Z")), Err(HandBack));
            // By jiff's name for a zone as well as the one asked for.
            let tz = jiff::tz::TimeZone::get("Canada/Pacific").unwrap();
            assert_eq!(vouch_zone("Canada/Pacific", &tz, ms("2027-01-01T00:00:00Z")), Err(HandBack));
        }
    }

    /// The stride of the walk through the years: a day and a bit, so that
    /// every hour of the day comes up, and shorter than `MARGIN_MS`, so that
    /// a stretch found by it, widened by the margin, is all of it.
    const STRIDE: i64 = 86400 + 7 * 3600 + 13 * 60 + 11;

    /// The moments asked about for one zone, in seconds: the years compared
    /// in strides, every clock change of the zone from both sides, and both
    /// ends of every listed stretch.
    fn moments(name: &str, zone: &jiff::tz::TimeZone) -> Vec<i64> {
        let (start, end) = (COMPARED_MS.start / 1000, COMPARED_MS.end / 1000);
        let mut moments = Vec::new();
        let mut at = start + 3 * 3600 + 17;
        while at < end {
            moments.push(at);
            at += STRIDE;
        }
        for change in zone.following(jiff::Timestamp::from_second(start).unwrap()) {
            let at = change.timestamp().as_second();
            if at >= end {
                break;
            }
            for around in [-3600, -1, 0, 1, 3600] {
                moments.push(at + around);
            }
        }
        let second = |t: &str| t.parse::<jiff::Timestamp>().unwrap().as_second();
        for (_, from, until) in READ_DIFFERENTLY.iter().filter(|l| l.0 == name) {
            for outside in [second(from) - 3600, second(from) - 1, second(until), second(until) + 3600] {
                moments.push(outside);
            }
        }
        moments.retain(|at| (start..end).contains(at));
        moments.sort_unstable();
        moments.dedup();
        moments
    }

    fn written(zone: &jiff::tz::TimeZone, second: i64) -> String {
        let l = zone.to_datetime(jiff::Timestamp::from_second(second).unwrap());
        format!("{:04}-{:02}-{:02} {:02}:{:02}:{:02}", l.year(), l.month(), l.day(), l.hour(), l.minute(), l.second())
    }

    /// bun's answers (rs/clock.mjs), started as `slack` is: with the zone in
    /// TZ, in an empty directory.
    fn ask_bun(zone: &str, seconds: &[i64], fresh: bool, directory: &std::path::Path) -> Vec<String> {
        use std::io::Write;
        use std::process::{Command, Stdio};
        let script = concat!(env!("CARGO_MANIFEST_DIR"), "/clock.mjs");
        let mut bun = Command::new("bun")
            .arg(script)
            .current_dir(directory)
            .env_clear()
            .env("PATH", std::env::var_os("PATH").unwrap_or_default())
            .env("HOME", directory)
            .env("TZ", zone)
            .envs(fresh.then_some(("FRESH", "1")))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .expect("this test needs bun on PATH");
        let asked: String = seconds.iter().map(|second| format!("{}\n", second * 1000)).collect();
        // The script reads every question before it answers the first.
        bun.stdin.take().unwrap().write_all(asked.as_bytes()).unwrap();
        let output = bun.wait_with_output().unwrap();
        assert!(output.status.success(), "bun failed for {zone}");
        let answers: Vec<String> = String::from_utf8(output.stdout).unwrap().lines().map(str::to_string).collect();
        assert_eq!(answers.len(), seconds.len(), "{zone}: as many answers as questions");
        answers
    }

    /// What came of comparing one zone with bun.
    struct Found {
        name: String,
        compared: usize,
        /// Moments read differently, with an example.
        differing: Vec<(i64, String)>,
        /// Differences that went away when bun was asked afresh.
        remembered_wrongly: usize,
    }

    fn compare_with_bun(name: &str, directory: &std::path::Path) -> Found {
        let zone = jiff::tz::TimeZone::get(name).unwrap_or_else(|_| panic!("{name}: not read"));
        let seconds = moments(name, &zone);
        let answers = ask_bun(name, &seconds, false, directory);
        let suspects: Vec<i64> = seconds.iter().zip(&answers).filter(|(second, theirs)| written(&zone, **second) != **theirs).map(|(second, _)| *second).collect();
        let again = ask_bun(name, &suspects, true, directory);
        let differing: Vec<(i64, String)> = suspects
            .iter()
            .zip(&again)
            .filter(|(second, theirs)| written(&zone, **second) != **theirs)
            .map(|(second, theirs)| (*second, format!("{} here, {theirs} in bun", written(&zone, *second))))
            .collect();
        Found { name: name.to_string(), compared: seconds.len(), remembered_wrongly: suspects.len() - differing.len(), differing }
    }

    /// Every zone name in jiff's database, against bun (which has to be on
    /// PATH; the one of .bun-version): the local time every 31 hours from
    /// 1970 to 2099, and around every clock change. Where the two differ, the
    /// zone and the stretch of time have to be listed in READ_DIFFERENTLY, so
    /// that the binary hands back what bun reads otherwise. When this fails
    /// because bun or the `jiff-tzdb` crate has moved to another edition of
    /// the tz database, put the lines it prints into the list. It takes a
    /// minute or two; without bun on PATH (and not on CI) it is skipped.
    #[cfg(unix)]
    #[test]
    fn every_zone_is_read_as_bun_reads_it() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        use std::sync::Mutex;
        if std::process::Command::new("bun").arg("--version").output().is_err() {
            assert!(std::env::var_os("CI").is_none(), "bun is not on PATH");
            eprintln!("bun is not on PATH: skipped");
            return;
        }
        let names: Vec<String> = jiff::tz::db().available().map(|name| name.as_str().to_string()).collect();
        assert!(names.len() > 500, "the database has {} zones", names.len());
        let directory = std::env::temp_dir().join(format!("slack-hub-zones-{}", std::process::id()));
        std::fs::create_dir_all(&directory).unwrap();
        let next = AtomicUsize::new(0);
        let found: Mutex<Vec<Found>> = Mutex::new(Vec::new());
        std::thread::scope(|scope| {
            for _ in 0..std::thread::available_parallelism().map_or(4, |n| n.get()).min(8) {
                scope.spawn(|| {
                    while let Some(name) = names.get(next.fetch_add(1, Ordering::Relaxed)) {
                        let zone = compare_with_bun(name, &directory);
                        found.lock().unwrap().push(zone);
                    }
                });
            }
        });
        let _ = std::fs::remove_dir_all(&directory);

        let mut found = found.into_inner().unwrap();
        found.sort_by(|a, b| a.name.cmp(&b.name));
        let compared: usize = found.iter().map(|zone| zone.compared).sum();
        let remembered: usize = found.iter().map(|zone| zone.remembered_wrongly).sum();
        println!("{} zones, {compared} local times compared with bun ({remembered} read right only when asked afresh)", found.len());
        assert!(found.len() == names.len() && compared > 10_000_000, "too little was compared: {} zones, {compared} answers", found.len());
        for zone in &found {
            if zone.differing.is_empty() && READ_DIFFERENTLY.iter().any(|l| l.0 == zone.name) {
                println!("{} is listed as read differently, but this bun agrees on it everywhere", zone.name);
            }
        }
        let mut wrong = Vec::new();
        for zone in &found {
            // Moments that differ less than 400 days apart are one stretch:
            // a difference that comes back every winter is one line.
            let mut stretches: Vec<(i64, i64, &str, bool)> = Vec::new();
            for (at, example) in &zone.differing {
                // As vouch reads the list: with the margin around each stretch.
                let covered = listed_in(READ_DIFFERENTLY, &zone.name, at * 1000);
                match stretches.last_mut() {
                    Some((_, until, _, all_covered)) if at - *until <= 400 * 86400 => {
                        *until = at + 1;
                        *all_covered &= covered;
                    }
                    _ => stretches.push((*at, at + 1, example.as_str(), covered)),
                }
            }
            for (from, until, example, covered) in stretches {
                if !covered {
                    let iso = |s: i64| jiff::Timestamp::from_second(s).unwrap().to_string();
                    wrong.push(format!("    (\"{}\", \"{}\", \"{}\"), // e.g. {example}", zone.name, iso(from), iso(until)));
                }
            }
        }
        assert!(wrong.is_empty(), "bun reads these differently, and they are not listed in READ_DIFFERENTLY:\n{}", wrong.join("\n"));
        // On macOS the binary answers only where the system's edition of the
        // data is one that was compared.
        #[cfg(target_os = "macos")]
        {
            let edition = system_edition();
            println!("bun's time zone data here: edition {}", edition.as_deref().unwrap_or("unknown"));
            match edition {
                Some(edition) => assert!(
                    MACOS_EDITIONS_COMPARED.contains(&edition.as_str()),
                    "every zone agrees with edition {edition} of the time zone data, which this Mac's ICU reads; the binary hands the local clock back on a Mac with it until {edition:?} is added to MACOS_EDITIONS_COMPARED"
                ),
                None => panic!("the edition of this Mac's time zone data cannot be told (/var/db/timezone/icutz), and the binary hands the local clock back here"),
            }
        }
    }

    fn info(key: &str, bias: i32) -> WindowsZoneInfo<'_> {
        // The second Sunday of March and the first of November, 02:00.
        WindowsZoneInfo { key, bias, dst_disabled: false, standard_date: [0, 11, 0, 1, 2, 0, 0, 0], daylight_date: [0, 3, 0, 2, 2, 0, 0, 0] }
    }

    /// ICU 78's windowsZones, as bun on Windows reads it.
    #[test]
    fn windows_zones_as_icu_maps_them() {
        let t = &WINDOWS_ZONES[..];
        assert!(t.windows(2).all(|w| (w[0].0, w[0].1) < (w[1].0, w[1].1)));
        // Every key has its 001 row, the one taken for any other region.
        let mut keys: Vec<&str> = t.iter().map(|r| r.0).collect();
        keys.dedup();
        assert!(keys.iter().all(|k| t.iter().any(|r| r.0 == *k && r.1 == "001")));
        assert_eq!(keys.len(), t.iter().filter(|r| r.1 == "001").count());
        // The table is for the ICU the zone names are from.
        assert!(include_str!("tznames.rs").contains(&format!("(ICU {})", crate::winzones::ICU)));

        let at = |key: &str, region: Option<&str>| windows_zone_in(t, key, region);
        assert_eq!(at("Tokyo Standard Time", Some("JP")), Some("Asia/Tokyo"));
        assert_eq!(at("Tokyo Standard Time", Some("PW")), Some("Pacific/Palau"));
        assert_eq!(at("Tokyo Standard Time", Some("US")), Some("Asia/Tokyo"));
        assert_eq!(at("Tokyo Standard Time", None), Some("Asia/Tokyo"));
        assert_eq!(at("Eastern Standard Time", Some("CA")), Some("America/Toronto"));
        assert_eq!(at("Eastern Standard Time", Some("US")), Some("America/New_York"));
        // The first of a list ICU gives several zones for.
        assert_eq!(at("Alaskan Standard Time", Some("US")), Some("America/Anchorage"));
        assert_eq!(at("UTC", Some("US")), Some("Etc/UTC"));
        // ICU's names are CLDR's: bun gives IANA's (tznames.rs).
        assert_eq!(at("India Standard Time", Some("IN")), Some("Asia/Calcutta"));
        assert_eq!(at("FLE Standard Time", Some("UA")), Some("Europe/Kiev"));
        assert_eq!(canonical_in(&crate::tznames::LOCAL_ZONE, "Asia/Calcutta"), Some("Asia/Kolkata"));
        assert_eq!(canonical_in(&crate::tznames::LOCAL_ZONE, "Europe/Kiev"), Some("Europe/Kyiv"));
        // A resource key: exact, case and all.
        assert_eq!(at("tokyo standard time", None), None);
        assert_eq!(at("Mars Standard Time", Some("JP")), None);
    }

    /// uprv_detectWindowsTimeZone's branches.
    #[test]
    fn windows_zone_as_icu_detects_it() {
        let zone = |i: &WindowsZoneInfo, region: Option<&str>| windows_zone(i, region);
        assert_eq!(zone(&info("Eastern Standard Time", 300), Some("CA")).as_deref(), Some("America/Toronto"));
        assert_eq!(zone(&info("Eastern Standard Time", 300), None).as_deref(), Some("America/New_York"));
        assert_eq!(zone(&info("Tokyo Standard Time", -540), Some("JP")).as_deref(), Some("Asia/Tokyo"));
        // An empty key (some remote desktop sessions): ICU searches the
        // registry by the localized name; handed back here.
        assert_eq!(zone(&info("", 300), Some("US")), None);
        assert_eq!(zone(&info("Mars Standard Time", 0), None), None);

        // Daylight saving time turned off: Windows clears both dates.
        let off = |key, bias| WindowsZoneInfo { dst_disabled: true, standard_date: [0; 8], daylight_date: [0; 8], ..info(key, bias) };
        assert_eq!(zone(&off("Eastern Standard Time", 300), Some("US")).as_deref(), Some("Etc/GMT+5"));
        assert_eq!(zone(&off("Tokyo Standard Time", -540), Some("JP")).as_deref(), Some("Etc/GMT-9"));
        assert_eq!(zone(&off("GMT Standard Time", 0), Some("GB")).as_deref(), Some("Etc/UTC"));
        // No Etc/GMT zone for half hours: the key's zone.
        assert_eq!(zone(&off("India Standard Time", -330), Some("IN")).as_deref(), Some("Asia/Calcutta"));
        // Turned off but with the dates still set: not off to the Control Panel.
        let half = WindowsZoneInfo { dst_disabled: true, daylight_date: [0, 11, 0, 1, 2, 0, 0, 0], ..info("Eastern Standard Time", 300) };
        assert_eq!(zone(&half, Some("US")).as_deref(), Some("America/New_York"));
        // No key, dates set alike: off.
        let keyless = WindowsZoneInfo { dst_disabled: true, daylight_date: [0, 11, 0, 1, 2, 0, 0, 0], ..info("", 300) };
        assert_eq!(zone(&keyless, None).as_deref(), Some("Etc/GMT+5"));
    }

    /// Every zone ICU can find on Windows has a name bun gives (tznames.rs)
    /// and rules in jiff's tz database, but those where jiff's rules are not
    /// ICU's, and Africa/Monrovia (Liberia, under `Greenwich Standard Time`):
    /// its 1970 offset, −00:44:30, is no whole number of minutes, so
    /// rs/tz.gen.mjs keeps no row for it and the binary hands it back.
    #[test]
    fn windows_zones_are_named() {
        let named = |z: &str| canonical_in(&crate::tznames::LOCAL_ZONE, z).map(|n| (n, jiff_zone(n).is_ok()));
        let mut from_icu: Vec<String> = WINDOWS_ZONES.iter().map(|r| r.2.to_string()).collect();
        // With daylight saving time off: Bias runs from UTC+14:00 to UTC-12:00.
        for hours in -14..=12 {
            let off = WindowsZoneInfo { dst_disabled: true, standard_date: [0; 8], daylight_date: [0; 8], ..info("UTC", hours * 60) };
            from_icu.push(windows_zone(&off, None).unwrap());
        }
        for z in &from_icu {
            match named(z) {
                Some((name, true)) => assert!(!name.is_empty()),
                Some((name, false)) => panic!("{z} → {name}: not in jiff"),
                None => assert_eq!(z, "Africa/Monrovia", "{z}: not in tznames.rs"),
            }
        }
    }

    /// The clock on Windows: what bun 1.4.5 gives for `new Date(t)`'s
    /// getters ([year, month, date, day, hours, minutes, seconds]).
    #[test]
    fn jiff_clock_as_bun_reads_it() {
        const T: [i64; 7] = [0, 946_684_799_999, 1_000_000_000_000, 1_710_054_000_000, 1_730_617_200_000, 1_767_225_600_000, 4_102_444_799_999];
        let want: [(&str, [[i32; 7]; 7]); 4] = [
            ("Asia/Tokyo", [[1970, 0, 1, 4, 9, 0, 0], [2000, 0, 1, 6, 8, 59, 59], [2001, 8, 9, 0, 10, 46, 40], [2024, 2, 10, 0, 16, 0, 0], [2024, 10, 3, 0, 16, 0, 0], [2026, 0, 1, 4, 9, 0, 0], [2100, 0, 1, 5, 8, 59, 59]]),
            ("America/New_York", [[1969, 11, 31, 3, 19, 0, 0], [1999, 11, 31, 5, 18, 59, 59], [2001, 8, 8, 6, 21, 46, 40], [2024, 2, 10, 0, 3, 0, 0], [2024, 10, 3, 0, 2, 0, 0], [2025, 11, 31, 3, 19, 0, 0], [2099, 11, 31, 4, 18, 59, 59]]),
            ("Asia/Kolkata", [[1970, 0, 1, 4, 5, 30, 0], [2000, 0, 1, 6, 5, 29, 59], [2001, 8, 9, 0, 7, 16, 40], [2024, 2, 10, 0, 12, 30, 0], [2024, 10, 3, 0, 12, 30, 0], [2026, 0, 1, 4, 5, 30, 0], [2100, 0, 1, 5, 5, 29, 59]]),
            ("Etc/GMT+5", [[1969, 11, 31, 3, 19, 0, 0], [1999, 11, 31, 5, 18, 59, 59], [2001, 8, 8, 6, 20, 46, 40], [2024, 2, 10, 0, 2, 0, 0], [2024, 10, 3, 0, 2, 0, 0], [2025, 11, 31, 3, 19, 0, 0], [2099, 11, 31, 4, 18, 59, 59]]),
        ];
        for (zone, rows) in want {
            let tz = jiff_zone(zone).unwrap();
            for (t, w) in T.iter().zip(rows) {
                let l = local_time_in(&tz, *t).unwrap();
                let got = [l.year, l.month0 as i32, l.day as i32, l.weekday as i32, l.hour as i32, l.minute as i32, l.second as i32];
                assert_eq!(got, w, "{zone} {t}");
            }
        }
        // `Date.parse` of a local time (TZ=America/New_York): bun 1.4.5.
        let ny = jiff_zone("America/New_York").unwrap();
        let wall = |s: &str| s.parse::<jiff::civil::DateTime>().unwrap().to_zoned_datetime(jiff::tz::TimeZone::UTC).unwrap().timestamp().as_millisecond();
        assert_eq!(wall_ms_in(&ny, wall("2024-03-10T01:30")), Ok(1_710_052_200_000.0));
        assert_eq!(wall_ms_in(&ny, wall("2024-03-10T03:30")), Ok(1_710_055_800_000.0));
        assert_eq!(wall_ms_in(&ny, wall("2024-11-03T00:30")), Ok(1_730_608_200_000.0));
        assert_eq!(wall_ms_in(&ny, wall("2026-07-01T12:00")), Ok(1_782_921_600_000.0));
        // The gap and the fold: handed back, as chrono's `single()` does.
        assert_eq!(wall_ms_in(&ny, wall("2024-03-10T02:30")), Err(HandBack));
        assert_eq!(wall_ms_in(&ny, wall("2024-11-03T01:30")), Err(HandBack));
    }

    /// On Windows with bun on PATH (CI installs it): the zone and the clock
    /// as bun gives them, without TZ (the system's: CI runs this again under
    /// other Windows zones and home regions) and with TZ.
    #[cfg(windows)]
    #[test]
    fn windows_clock_as_bun_gives_it() {
        const T: [i64; 7] = [0, 946_684_799_999, 1_000_000_000_000, 1_710_054_000_000, 1_730_617_200_000, 1_767_225_600_000, 4_102_444_799_999];
        let probe = format!(
            "const z=Intl.DateTimeFormat().resolvedOptions().timeZone;console.log(JSON.stringify({{z,local:{T:?}.map(t=>{{const d=new Date(t);return[d.getFullYear(),d.getMonth(),d.getDate(),d.getDay(),d.getHours(),d.getMinutes(),d.getSeconds()]}})}}))"
        );
        let bun = |tz: Option<&str>| -> Option<serde_json::Value> {
            let mut cmd = std::process::Command::new("bun");
            cmd.args(["-e", &probe]).env_remove("TZ").env_remove("TZDIR");
            if let Some(tz) = tz {
                cmd.env("TZ", tz);
            }
            let out = cmd.output().ok()?;
            assert!(out.status.success(), "bun: {}", String::from_utf8_lossy(&out.stderr));
            Some(serde_json::from_slice(&out.stdout).expect("bun's JSON"))
        };
        let ours = |name: &str| -> serde_json::Value {
            let tz = jiff_zone(name).unwrap();
            let local: Vec<_> = T.iter().map(|t| {
                let l = local_time_in(&tz, *t).unwrap();
                serde_json::json!([l.year, l.month0, l.day, l.weekday, l.hour, l.minute, l.second])
            }).collect();
            serde_json::json!({ "z": name, "local": local })
        };
        let Some(system) = bun(None) else {
            assert!(std::env::var_os("CI").is_none(), "bun is not on PATH");
            eprintln!("bun is not on PATH: skipped");
            return;
        };
        let name = system_zone().unwrap_or_else(|_| panic!("no zone for what bun calls {}", system["z"]));
        eprintln!("system zone: {name}");
        assert_eq!(system["z"], name);
        // Where vouch lets the binary answer, it answers as bun does.
        let vouched = |v: &serde_json::Value| -> serde_json::Value {
            let local: Vec<_> = v["local"].as_array().unwrap().iter().zip(T).filter(|(_, t)| vouch(name, *t).is_ok()).map(|(l, _)| l.clone()).collect();
            serde_json::json!(local)
        };
        assert_eq!(vouched(&ours(name)), vouched(&system));
        for tz in ["Asia/Tokyo", "Asia/Calcutta", "US/Pacific", "Europe/Kiev", "EST5EDT", "UTC", "Etc/GMT+5"] {
            let name = canonical(tz).unwrap();
            assert_eq!(ours(name), bun(Some(tz)).unwrap(), "TZ={tz}");
        }
    }
}
