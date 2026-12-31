//! Time-zone conversion for DOS timestamps, and the fixed time that
//! `--reproducible` archives carry.

use crate::error::{CliError, CliResult};
use jiff::civil::DateTime;
use jiff::tz::TimeZone;
use oxiarc_archive::zip::DosDateTime;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// 1980-01-01 00:00:00 UTC, the earliest time a ZIP can hold.
const DOS_EPOCH_SECS: u64 = 315_532_800;

/// Interpret a DOS timestamp as local time. In the hour that daylight
/// saving repeats, the first occurrence is assumed.
pub fn dos_to_system(dos: DosDateTime) -> Option<SystemTime> {
    let (year, month, day, hour, minute, second) = dos.fields();
    let civil = DateTime::new(
        i16::try_from(year).ok()?,
        i8::try_from(month).ok()?,
        i8::try_from(day).ok()?,
        i8::try_from(hour).ok()?,
        i8::try_from(minute).ok()?,
        i8::try_from(second).ok()?,
        0,
    )
    .ok()?;
    let zoned = civil.to_zoned_datetime(TimeZone::system()).ok()?;
    // DOS times start in 1980, so the number is positive everywhere.
    let secs = u64::try_from(zoned.timestamp().as_second()).ok()?;
    UNIX_EPOCH.checked_add(Duration::from_secs(secs))
}

/// The local wall-clock time of an instant, in DOS form.
pub fn system_to_dos(time: SystemTime) -> DosDateTime {
    let Ok(timestamp) = jiff::Timestamp::try_from(time) else {
        return DosDateTime::EPOCH;
    };
    let local = timestamp.to_zoned_datetime(TimeZone::system());
    let small = |value: i8| u8::try_from(value).unwrap_or(0);
    DosDateTime::from_fields(
        i32::from(local.year()),
        small(local.month()),
        small(local.day()),
        small(local.hour()),
        small(local.minute()),
        small(local.second()),
    )
}

/// Seconds since the Unix epoch, zero for earlier times.
pub fn unix_secs(time: SystemTime) -> u64 {
    time.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// Seconds since the Unix epoch, negative for earlier times.
pub fn signed_unix_secs(time: SystemTime) -> i64 {
    match time.duration_since(UNIX_EPOCH) {
        Ok(after) => i64::try_from(after.as_secs()).unwrap_or(i64::MAX),
        Err(before) => i64::try_from(before.duration().as_secs())
            .map(|s| -s)
            .unwrap_or(i64::MIN),
    }
}

/// `SOURCE_DATE_EPOCH`, if set.
///
/// See <https://reproducible-builds.org/specs/source-date-epoch/>, which
/// asks for malformed values to be an error rather than be ignored.
pub fn source_date_epoch() -> CliResult<Option<u64>> {
    let Some(value) = std::env::var_os("SOURCE_DATE_EPOCH") else {
        return Ok(None);
    };
    value
        .to_str()
        .and_then(|v| v.parse::<u64>().ok())
        .map(Some)
        .ok_or_else(|| {
            CliError::usage(format!(
                "SOURCE_DATE_EPOCH must be a number of seconds, not '{}'",
                value.to_string_lossy()
            ))
        })
}

/// The timestamp for `--reproducible`: `SOURCE_DATE_EPOCH`, else 1980-01-01.
pub fn reproducible_time() -> CliResult<SystemTime> {
    let secs = source_date_epoch()?.unwrap_or(DOS_EPOCH_SECS);
    UNIX_EPOCH
        .checked_add(Duration::from_secs(secs))
        .ok_or_else(|| CliError::usage("SOURCE_DATE_EPOCH is out of range"))
}
