// Versions as FastViewer's releases name them: "v1.32.1", "1.32.1", "1.32.1.0" (1.x's .NET form) and 2.0's
// "2.0.0", "2.0.0-beta.1", "2.0.0-dev.1". Ordered like semantic versioning: numbers first, then a version WITH a
// pre-release part is older than the same version without one (2.0.0-beta.1 < 2.0.0), pre-release parts compare
// piece by piece (numbers as numbers, numbers before words). So every 2.0.x is newer than every 1.x.

use std::cmp::Ordering;
use std::fmt;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Version {
    /// major, minor, patch, and 1.x's fourth number (0 when not given).
    pub nums: [u64; 4],
    /// "beta.1", "dev.1"; empty for a normal release.
    pub pre: String,
}

impl Version {
    /// Reads "v2.0.0-beta.1", "1.32.1", "1.32.1.0", "2.0"; build metadata after '+' is ignored. None when it isn't a version.
    pub fn parse(s: &str) -> Option<Version> {
        let s = s.trim();
        let s = s.strip_prefix(['v', 'V']).unwrap_or(s);
        let s = s.split('+').next().unwrap_or("");
        let (core, pre) = match s.find('-') {
            Some(i) if i + 1 < s.len() => (&s[..i], &s[i + 1..]),
            Some(_) => return None, // "2.0.0-": a dash with nothing after it
            None => (s, ""),
        };
        let parts: Vec<&str> = core.split('.').collect();
        if parts.is_empty() || parts.len() > 4 {
            return None;
        }
        let mut nums = [0u64; 4];
        for (i, p) in parts.iter().enumerate() {
            if p.is_empty() || !p.bytes().all(|b| b.is_ascii_digit()) || p.len() > 9 {
                return None;
            }
            nums[i] = p.parse().ok()?;
        }
        if parts.len() < 2 {
            return None; // "2" alone isn't a release name
        }
        if !pre.is_empty() && !pre.split('.').all(|x| !x.is_empty() && x.bytes().all(|b| b.is_ascii_alphanumeric())) {
            return None;
        }
        Some(Version { nums, pre: pre.to_string() })
    }

    /// True for "2.0.0-beta.1" and the like.
    pub fn is_prerelease(&self) -> bool {
        !self.pre.is_empty()
    }

    /// "2.0.0" / "2.0.0-beta.1" / "1.32.1" (the fourth number only when it isn't 0).
    pub fn short(&self) -> String {
        let mut s = format!("{}.{}.{}", self.nums[0], self.nums[1], self.nums[2]);
        if self.nums[3] != 0 {
            s += &format!(".{}", self.nums[3]);
        }
        if !self.pre.is_empty() {
            s += "-";
            s += &self.pre;
        }
        s
    }

    /// Same major.minor.patch (and fourth number) as `o`, whatever the pre-release part.
    pub fn same_numbers(&self, o: &Version) -> bool {
        self.nums == o.nums
    }
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.short())
    }
}

impl Ord for Version {
    fn cmp(&self, o: &Self) -> Ordering {
        match self.nums.cmp(&o.nums) {
            Ordering::Equal => {}
            other => return other,
        }
        match (self.pre.is_empty(), o.pre.is_empty()) {
            (true, true) => return Ordering::Equal,
            (true, false) => return Ordering::Greater,
            (false, true) => return Ordering::Less,
            _ => {}
        }
        let a: Vec<&str> = self.pre.split('.').collect();
        let b: Vec<&str> = o.pre.split('.').collect();
        for (x, y) in a.iter().zip(b.iter()) {
            let xn = x.bytes().all(|c| c.is_ascii_digit());
            let yn = y.bytes().all(|c| c.is_ascii_digit());
            let c = match (xn, yn) {
                (true, true) => x.parse::<u64>().unwrap_or(0).cmp(&y.parse::<u64>().unwrap_or(0)),
                (true, false) => Ordering::Less,
                (false, true) => Ordering::Greater,
                (false, false) => x.cmp(y),
            };
            if c != Ordering::Equal {
                return c;
            }
        }
        a.len().cmp(&b.len())
    }
}

impl PartialOrd for Version {
    fn partial_cmp(&self, o: &Self) -> Option<Ordering> {
        Some(self.cmp(o))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn v(s: &str) -> Version {
        Version::parse(s).unwrap()
    }
    #[test]
    fn order() {
        assert!(v("2.0.0") > v("1.32.1"));
        assert!(v("2.0.0-dev.1") > v("1.99.99.99"));
        assert!(v("2.0.0-beta.1") < v("2.0.0"));
        assert!(v("2.0.0-beta.2") < v("2.0.0-beta.10"));
        assert!(v("2.0.0-alpha") < v("2.0.0-beta"));
        assert!(v("2.0.0-beta") < v("2.0.0-beta.1"));
        assert!(v("2.0.0-dev.1") > v("2.0.0-beta.1")); // words compare alphabetically (semver): beta < dev < rc
        assert!(v("2.0.0-rc.1") > v("2.0.0-beta.9"));
        assert_eq!(v("1.32.1.0"), v("v1.32.1"));
        assert!(Version::parse("2.0.0-").is_none());
        assert!(Version::parse("latest").is_none());
    }
}
