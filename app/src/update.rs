//! Asks GitHub once per start whether there is a newer release. Nothing about
//! the user is sent; downloading is up to them.

use std::{thread, time::Duration};

use serde::Deserialize;
use tauri::{AppHandle, Emitter, Manager};

use crate::{shell, web};

const REPOSITORY: &str = "yklcsf/ametist";
const TIMEOUT: Duration = Duration::from_secs(20);
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Year, release and fix, as in 27.1 or 27.1.2.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Version(u16, u16, u16);

impl Version {
    fn parse(text: &str) -> Option<Self> {
        let numbers: Vec<u16> =
            text.strip_prefix('v').unwrap_or(text).split('.').map(|n| n.parse().ok()).collect::<Option<_>>()?;
        match numbers[..] {
            [year, release] => Some(Self(year, release, 0)),
            [year, release, fix] => Some(Self(year, release, fix)),
            _ => None,
        }
    }
}

impl std::fmt::Display for Version {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "{}.{}", self.0, self.1)?;
        if self.2 > 0 {
            write!(f, ".{}", self.2)?;
        }
        Ok(())
    }
}

/// The newer version, once one has been found.
#[derive(Default)]
pub struct Found(pub std::sync::OnceLock<String>);

#[derive(Deserialize)]
struct Release {
    tag_name: String,
}

pub fn current() -> String {
    Version::parse(VERSION).map_or_else(|| VERSION.to_owned(), |v| v.to_string())
}

fn latest() -> Option<Version> {
    let agent = web::agent(|config| config.timeout_global(Some(TIMEOUT)));
    let address = format!("https://api.github.com/repos/{REPOSITORY}/releases/latest");
    let answer = agent.get(address).call().ok()?.body_mut().read_to_string().ok()?;
    Version::parse(&serde_json::from_str::<Release>(&answer).ok()?.tag_name)
}

pub fn check(app: &AppHandle) {
    let app = app.clone();
    thread::spawn(move || {
        if let Some(version) = latest().filter(|v| Version::parse(VERSION).is_some_and(|own| *v > own)) {
            let _ = app.state::<Found>().0.set(version.to_string());
            let _ = app.emit("update", version.to_string());
        }
    });
}

pub fn open_page() {
    shell::open(&format!("https://github.com/{REPOSITORY}/releases/latest"));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn version(text: &str) -> Version {
        Version::parse(text).unwrap()
    }

    #[test]
    fn reads_and_writes_versions() {
        for (text, shown) in [("v27.1", "27.1"), ("27.1.0", "27.1"), ("v27.1.2", "27.1.2"), ("v28.10", "28.10")] {
            assert_eq!(version(text).to_string(), shown);
        }
        for bad in ["", "v", "27", "27.x", "27.1.2.3", "27.1/../x", "27.-1"] {
            assert_eq!(Version::parse(bad), None, "{bad}");
        }
        assert!(Version::parse(VERSION).is_some());
    }

    #[test]
    fn orders_versions_by_number() {
        assert!(version("27.10") > version("27.9.3"));
        assert!(version("28.1") > version("27.12"));
        assert!(version("27.1.1") > version("27.1"));
        assert_eq!(version("v27.1"), version("27.1.0"));
    }
}
