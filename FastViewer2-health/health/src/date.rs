// Calendar dates (the log is kept per local day) with day arithmetic for streaks and the monthly roll-up.

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct Date {
    pub y: i32,
    pub m: u8,
    pub d: u8,
}

impl Date {
    pub const fn new(y: i32, m: u8, d: u8) -> Date {
        Date { y, m, d }
    }

    /// Days since 1970-01-01 (Howard Hinnant's days_from_civil).
    pub fn days(self) -> i64 {
        let y = self.y as i64 - if self.m <= 2 { 1 } else { 0 };
        let era = if y >= 0 { y } else { y - 399 } / 400;
        let yoe = y - era * 400;
        let m = self.m as i64;
        let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + self.d as i64 - 1;
        let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
        era * 146097 + doe - 719468
    }

    pub fn from_days(z: i64) -> Date {
        let z = z + 719468;
        let era = if z >= 0 { z } else { z - 146096 } / 146097;
        let doe = z - era * 146097;
        let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
        let y = yoe + era * 400;
        let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
        let mp = (5 * doy + 2) / 153;
        let d = (doy - (153 * mp + 2) / 5 + 1) as u8;
        let m = if mp < 10 { mp + 3 } else { mp - 9 } as u8;
        Date { y: (y + if m <= 2 { 1 } else { 0 }) as i32, m, d }
    }

    pub fn add(self, n: i64) -> Date {
        Date::from_days(self.days() + n)
    }

    /// The month as a number that counts up by one each month (for "older than 12 months").
    pub fn month_index(self) -> i32 {
        self.y * 12 + self.m as i32 - 1
    }

    pub fn valid(self) -> bool {
        self.m >= 1 && self.m <= 12 && self.d >= 1 && self.d <= 31 && Date::from_days(self.days()) == self && self.y >= 1970 && self.y < 3000
    }

    /// "2026-12-05"
    pub fn parse(s: &str) -> Option<Date> {
        let mut it = s.split('-');
        let y = it.next()?.parse().ok()?;
        let m = it.next()?.parse().ok()?;
        let d = it.next()?.parse().ok()?;
        if it.next().is_some() {
            return None;
        }
        let dt = Date::new(y, m, d);
        dt.valid().then_some(dt)
    }

    /// "Dec 5" (English: the diagnostics are English, like the error report).
    pub fn short_en(self) -> String {
        const M: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
        format!("{} {}", M[(self.m.clamp(1, 12) - 1) as usize], self.d)
    }
}

impl std::fmt::Display for Date {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{:04}-{:02}-{:02}", self.y, self.m, self.d)
    }
}
