use serde::Serialize;

pub const ORGANIZATION: &str = "Vidyasagar Academy";
pub const DEVELOPERS: &str = "Prof. Dattaraj S. Vidyasagar & Prof. Yash D. Vidyasagar";
pub const WEBSITE: &str = "https://vsa.edu.in/software/";
pub const EMAIL: &str = "softinquiry@vsa.edu.in";

/// Product details shown in the About box and the status bar.
/// The version always comes from tauri.conf.json.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct AppInfo {
    pub name: String,
    pub version: String,
    pub organization: String,
    pub developers: String,
    pub website: String,
    pub email: String,
    pub copyright: String,
}

impl AppInfo {
    pub fn new(name: &str, version: &str, year: u32) -> Self {
        Self {
            name: name.to_owned(),
            version: version.to_owned(),
            organization: ORGANIZATION.to_owned(),
            developers: DEVELOPERS.to_owned(),
            website: WEBSITE.to_owned(),
            email: EMAIL.to_owned(),
            copyright: format!("© {year} {ORGANIZATION}. Licensed under the GNU GPL v3."),
        }
    }
}

/// Current calendar year (UTC), computed without extra crates.
pub fn current_year() -> u32 {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    year_from_unix_days(secs / 86_400)
}

/// Converts days since 1970-01-01 to the civil year (Howard Hinnant's algorithm).
fn year_from_unix_days(days: u64) -> u32 {
    let z = days as i64 + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    u32::try_from(year).unwrap_or(1970)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn info_carries_academy_details() {
        let info = AppInfo::new("Claude Migration Utility", "0.0.1", 2026);
        assert_eq!(info.version, "0.0.1");
        assert_eq!(info.organization, "Vidyasagar Academy");
        assert_eq!(info.website, "https://vsa.edu.in/software/");
        assert_eq!(info.email, "softinquiry@vsa.edu.in");
        assert!(info.copyright.contains("2026"));
    }

    #[test]
    fn serializes_camel_case() {
        let info = AppInfo::new("X", "1.2.3", 2026);
        let v = serde_json::to_value(&info).expect("serialize");
        assert_eq!(v["version"], "1.2.3");
        assert!(v.get("developers").is_some());
    }

    #[test]
    fn civil_year_conversion() {
        assert_eq!(year_from_unix_days(0), 1970);
        assert_eq!(year_from_unix_days(10_957), 2000); // 2000-01-01
        assert_eq!(year_from_unix_days(20_818), 2026); // 2026-12-31
        assert_eq!(year_from_unix_days(20_819), 2027); // 2027-01-01
    }

    #[test]
    fn version_matches_tauri_conf() {
        let conf: serde_json::Value =
            serde_json::from_str(include_str!("../tauri.conf.json")).expect("tauri.conf.json");
        assert_eq!(conf["version"], env!("CARGO_PKG_VERSION"));
    }
}
