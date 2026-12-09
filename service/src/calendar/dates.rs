//! Dates du calendrier, sans bibliothèque : mois, jours et horodatages UTC.

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Month {
    pub year: i32,
    /// 1 à 12.
    pub month: u32,
}

impl Month {
    /// Lit « AAAA-MM ».
    pub fn parse(text: &str) -> Option<Self> {
        let (y, m) = text.split_once('-')?;
        let year: i32 = y.parse().ok()?;
        let month: u32 = m.parse().ok()?;
        ((1900..=2200).contains(&year) && (1..=12).contains(&month) && m.len() == 2)
            .then_some(Self { year, month })
    }

    pub fn prefix(self) -> String {
        format!("{:04}-{:02}-", self.year, self.month)
    }

    pub fn days(self) -> u32 {
        match self.month {
            2 if is_leap(self.year) => 29,
            2 => 28,
            4 | 6 | 9 | 11 => 30,
            _ => 31,
        }
    }

    pub fn first(self) -> String {
        format!("{}01", self.prefix())
    }

    pub fn last(self) -> String {
        format!("{}{:02}", self.prefix(), self.days())
    }

    pub fn day(self, d: u32) -> String {
        format!("{}{d:02}", self.prefix())
    }

    /// Début du mois et du mois suivant, en secondes UTC.
    pub fn bounds(self) -> (i64, i64) {
        let start = days_from_civil(self.year, self.month, 1) * 86_400;
        (start, start + i64::from(self.days()) * 86_400)
    }
}

/// « AAAA-MM-JJ » valide.
pub fn is_date(text: &str) -> bool {
    text.len() == 10
        && text.get(..7).and_then(Month::parse).is_some_and(|m| {
            text.get(7..8) == Some("-")
                && text
                    .get(8..)
                    .and_then(|d| d.parse::<u32>().ok())
                    .is_some_and(|d| (1..=m.days()).contains(&d))
        })
}

/// « HH:MM » valide.
pub fn is_time(text: &str) -> bool {
    let Some((h, m)) = text.split_once(':') else {
        return false;
    };
    h.len() == 2
        && m.len() == 2
        && h.parse::<u32>().is_ok_and(|h| h < 24)
        && m.parse::<u32>().is_ok_and(|m| m < 60)
}

/// Date « AAAA-MM-JJ » d'un horodatage UTC.
pub fn date_of(secs: i64) -> String {
    let (y, m, d) = civil_from_days(secs.div_euclid(86_400));
    format!("{y:04}-{m:02}-{d:02}")
}

fn is_leap(y: i32) -> bool {
    (y % 4 == 0 && y % 100 != 0) || y % 400 == 0
}

// Algorithmes de Howard Hinnant (jours depuis le 1er janvier 1970).
fn days_from_civil(y: i32, m: u32, d: u32) -> i64 {
    let y = i64::from(y) - i64::from(m <= 2);
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let m = i64::from(m);
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + i64::from(d) - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (yoe + era * 400 + i64::from(m <= 2), m, d)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn months_and_days() {
        let m = Month::parse("2028-02").unwrap();
        assert_eq!(m.days(), 29);
        assert_eq!(m.last(), "2028-02-29");
        assert!(Month::parse("2026-13").is_none());
        assert!(Month::parse("2026-1").is_none());
        assert!(is_date("2026-12-31"));
        assert!(!is_date("2026-11-31"));
        assert!(is_time("09:05"));
        assert!(!is_time("24:00"));
    }

    #[test]
    fn horodatages() {
        let (start, end) = Month::parse("2026-12").unwrap().bounds();
        assert_eq!(date_of(start), "2026-12-01");
        assert_eq!(date_of(end - 1), "2026-12-31");
        assert_eq!(date_of(0), "1970-01-01");
    }
}
