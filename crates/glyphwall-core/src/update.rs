//! What an update is: a small manifest next to the release, naming its version and the SHA-256 of
//! the package. Fetching and installing is `glyphwall update`'s work.

use std::path::Path;

/// Lies next to the programs of a downloaded release. A copy built from source has none, and is
/// therefore never replaced behind its builder's back.
pub const MARKER: &str = "release.txt";

/// The programs a package has to hold, all of them or none.
pub const PROGRAMS: [&str; 4] =
    ["glyphwall.exe", "glyphwalld.exe", "glyphwall-ui.exe", "glyphwall-player.exe"];

pub fn updatable(folder: &Path) -> bool {
    folder.join(MARKER).is_file()
}

/// `1.2.3`, and nothing looser: it becomes part of a file name.
pub fn version(text: &str) -> Option<[u32; 3]> {
    let mut parts = text.split('.');
    let mut out = [0; 3];
    for slot in &mut out {
        let part = parts.next()?;
        if part.is_empty() || !part.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        *slot = part.parse().ok()?;
    }
    parts.next().is_none().then_some(out)
}

#[derive(Debug, PartialEq, Eq)]
pub struct Manifest {
    pub version: String,
    /// Of the package, in lower case.
    pub sha256: String,
}

impl Manifest {
    /// The version on the first line, the checksum on the second.
    pub fn parse(text: &str) -> Option<Self> {
        let mut lines = text.lines().map(str::trim);
        let (number, sum) = (lines.next()?, lines.next()?.to_ascii_lowercase());
        version(number)?;
        (sum.len() == 64 && sum.bytes().all(|b| b.is_ascii_hexdigit()))
            .then(|| Self { version: number.into(), sha256: sum })
    }

    pub fn is_newer_than(&self, current: &str) -> bool {
        version(&self.version) > version(current)
    }

    pub fn package(&self) -> String {
        format!("GlyphWall-{}-windows-x64", self.version)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_well_formed_and_newer_version_counts() {
        let sum = "AB".repeat(32);
        let manifest = Manifest::parse(&format!("1.10.0\r\n{sum}\r\n")).unwrap();
        assert_eq!(manifest.sha256, "ab".repeat(32));
        assert_eq!(manifest.package(), "GlyphWall-1.10.0-windows-x64");
        assert!(manifest.is_newer_than("1.9.3"));
        assert!(!manifest.is_newer_than("1.10.0") && !manifest.is_newer_than("2.0.0"));
        for bad in ["v1.0.0", "1.0", "1.0.0.1", "1.0.+1", r"1.0.0\..", ""] {
            assert_eq!(version(bad), None, "{bad}");
        }
        assert_eq!(Manifest::parse("1.0.0\nabc"), None);
        assert_eq!(Manifest::parse("<html>Not Found</html>"), None);
    }
}
