//! Excel serial dates: days since the start of 1900 (or 1904) plus the fraction of the day.

const MS_PER_DAY: i64 = 86_400_000;

/// 31 December 9999, the last day Excel can show.
const LAST_SERIAL: f64 = 2_958_466.0;

/// Days between the 1900 and 1904 epochs, including the leap day that never existed.
pub(super) const OFFSET_1904: f64 = 1462.0;

pub(super) struct Names {
    pub months: [&'static str; 12],
    pub months_short: [&'static str; 12],
    /// Sunday first.
    pub days: [&'static str; 7],
    pub days_short: [&'static str; 7],
    pub day_halves: [&'static str; 2],
}

pub(super) const TURKISH: Names = Names {
    months: [
        "Ocak", "Şubat", "Mart", "Nisan", "Mayıs", "Haziran", "Temmuz", "Ağustos", "Eylül", "Ekim",
        "Kasım", "Aralık",
    ],
    months_short: [
        "Oca", "Şub", "Mar", "Nis", "May", "Haz", "Tem", "Ağu", "Eyl", "Eki", "Kas", "Ara",
    ],
    days: [
        "Pazar",
        "Pazartesi",
        "Salı",
        "Çarşamba",
        "Perşembe",
        "Cuma",
        "Cumartesi",
    ],
    days_short: ["Paz", "Pzt", "Sal", "Çar", "Per", "Cum", "Cmt"],
    day_halves: ["ÖÖ", "ÖS"],
};

pub(super) const ENGLISH: Names = Names {
    months: [
        "January",
        "February",
        "March",
        "April",
        "May",
        "June",
        "July",
        "August",
        "September",
        "October",
        "November",
        "December",
    ],
    months_short: [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ],
    days: [
        "Sunday",
        "Monday",
        "Tuesday",
        "Wednesday",
        "Thursday",
        "Friday",
        "Saturday",
    ],
    days_short: ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"],
    day_halves: ["AM", "PM"],
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Moment {
    pub year: u32,
    pub month: u32,
    /// Serial 0 is shown by Excel as day 0 of January 1900.
    pub day: u32,
    /// 0 is Sunday.
    pub weekday: usize,
    pub hour: u32,
    pub minute: u32,
    pub second: u32,
    pub millisecond: u32,
    pub total_seconds: u64,
}

impl Moment {
    /// Interprets a 1900-based serial, rounded to `resolution_ms`. `None` where Excel shows `#####`.
    pub fn from_serial(serial: f64, resolution_ms: i64) -> Option<Self> {
        if !(0.0..LAST_SERIAL).contains(&serial) {
            return None;
        }
        // Milliseconds first: it removes binary noise such as 10:20 stored as 0.43055555555555.
        let exact = (serial * MS_PER_DAY as f64).round() as i64;
        let ms = (exact + resolution_ms / 2) / resolution_ms * resolution_ms;
        let (days, ms_of_day) = (ms / MS_PER_DAY, ms % MS_PER_DAY);
        if days as f64 >= LAST_SERIAL {
            return None;
        }
        let (year, month, day) = match days {
            0 => (1900, 1, 0),
            // Lotus 1-2-3 treated 1900 as a leap year and Excel kept the extra day.
            60 => (1900, 2, 29),
            _ => civil_date(if days < 60 { days } else { days - 1 }),
        };
        let seconds = (ms_of_day / 1000) as u32;
        Some(Self {
            year,
            month,
            day,
            weekday: ((days + 6) % 7) as usize,
            hour: seconds / 3600,
            minute: seconds / 60 % 60,
            second: seconds % 60,
            millisecond: (ms_of_day % 1000) as u32,
            total_seconds: (ms / 1000) as u64,
        })
    }
}

/// Gregorian date of `day` where 1 is 1 January 1900 (Howard Hinnant's `civil_from_days`).
fn civil_date(day: i64) -> (u32, u32, u32) {
    // 693_900 is the distance from 1 March 0000 to 31 December 1899.
    let z = day + 693_900;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let shifted_month = (5 * doy + 2) / 153;
    let day = doy - (153 * shifted_month + 2) / 5 + 1;
    let month = if shifted_month < 10 {
        shifted_month + 3
    } else {
        shifted_month - 9
    };
    let year = yoe + era * 400 + i64::from(month <= 2);
    (year as u32, month as u32, day as u32)
}

/// Serial number of an ISO 8601 value, used by cells of type `d`.
pub(super) fn serial_from_iso(text: &str, date1904: bool) -> Option<f64> {
    let text = text.trim().trim_end_matches('Z');
    let (date, time) = match text.split_once('T') {
        Some((d, t)) => (Some(d), Some(t)),
        None if text.contains(':') => (None, Some(text)),
        None => (Some(text), None),
    };
    let mut serial = match date {
        Some(d) => iso_days(d)? as f64 - if date1904 { OFFSET_1904 } else { 0.0 },
        None => 0.0,
    };
    if let Some(time) = time {
        let mut parts = time.split(':');
        let hours: u32 = parts.next()?.parse().ok().filter(|h| *h < 24)?;
        let minutes: u32 = parts.next()?.parse().ok().filter(|m| *m < 60)?;
        let seconds: f64 = parts.next().map_or(Some(0.0), |s| s.parse().ok())?;
        if parts.next().is_some() || !(0.0..60.0).contains(&seconds) {
            return None;
        }
        serial += (f64::from(hours * 3600 + minutes * 60) + seconds) / 86_400.0;
    }
    (serial >= 0.0).then_some(serial)
}

fn iso_days(date: &str) -> Option<i64> {
    let mut parts = date.split('-');
    let year: u32 = parts.next()?.parse().ok()?;
    let month: u32 = parts.next()?.parse().ok()?;
    let day: u32 = parts.next()?.parse().ok()?;
    if parts.next().is_some() || !(1900..=9999).contains(&year) {
        return None;
    }
    // Days since 1 March 0000, the inverse of `civil_date`.
    let shifted_year = i64::from(year) - i64::from(month <= 2);
    let era = shifted_year / 400;
    let yoe = shifted_year % 400;
    let doy = (153 * ((i64::from(month) + 9) % 12) + 2) / 5 + i64::from(day) - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 693_900;
    // Converting back rejects dates such as 31 April.
    (civil_date(days) == (year, month, day)).then_some(if days < 60 { days } else { days + 1 })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn date(serial: f64) -> (u32, u32, u32, usize) {
        let m = Moment::from_serial(serial, 1000).unwrap();
        (m.year, m.month, m.day, m.weekday)
    }

    #[test]
    fn serials_follow_excel_including_its_1900_leap_day() {
        assert_eq!(date(0.0), (1900, 1, 0, 6));
        assert_eq!(date(1.0), (1900, 1, 1, 0));
        assert_eq!(date(59.0), (1900, 2, 28, 2));
        assert_eq!(date(60.0), (1900, 2, 29, 3));
        assert_eq!(date(61.0), (1900, 3, 1, 4));
        assert_eq!(date(45_000.0), (2023, 3, 15, 3));
        assert_eq!(date(45_351.0), (2024, 2, 29, 4));
        assert_eq!(date(2_958_465.0), (9999, 12, 31, 5));
        assert_eq!(date(OFFSET_1904), (1904, 1, 1, 5));
        assert!(Moment::from_serial(-1.0, 1000).is_none());
        assert!(Moment::from_serial(2_958_466.0, 1000).is_none());
        assert!(Moment::from_serial(f64::NAN, 1000).is_none());
    }

    #[test]
    fn time_is_rounded_to_the_shown_unit_and_carries_into_the_date() {
        let noisy = Moment::from_serial(0.430_555_555_555_555_6, 1000).unwrap();
        assert_eq!((noisy.hour, noisy.minute, noisy.second), (10, 20, 0));
        let almost_midnight = Moment::from_serial(45_000.999_999_9, 1000).unwrap();
        assert_eq!((almost_midnight.day, almost_midnight.hour), (16, 0));
    }

    #[test]
    fn iso_dates_round_trip_and_impossible_dates_are_refused() {
        assert_eq!(serial_from_iso("2023-03-15", false), Some(45_000.0));
        assert_eq!(
            serial_from_iso("2023-03-15T12:00:00", false),
            Some(45_000.5)
        );
        assert_eq!(serial_from_iso("1904-01-01", true), Some(0.0));
        assert_eq!(serial_from_iso("1900-01-01", false), Some(1.0));
        assert_eq!(serial_from_iso("06:00:00", false), Some(0.25));
        for bad in [
            "2023-04-31",
            "2023-13-01",
            "bugün",
            "2023-03-15T25:00:00",
            "",
        ] {
            assert_eq!(serial_from_iso(bad, false), None, "{bad}");
        }
    }
}
