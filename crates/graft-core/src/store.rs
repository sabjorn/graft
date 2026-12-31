//! What gets persisted, how it is keyed, and how old records are brought forward (F18-F20).
//!
//! All of it is pure: the record types, the URL-pattern matching that decides which saved
//! design applies to a page, and the migrations. `graft-extension` supplies the IndexedDB
//! around it. That split is what makes F20's migration an ordinary `cargo test`.

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// The record version this build writes.
///
/// Bump this when the stored shape changes, add the old shape to [`StoredRecord`], and extend
/// [`migrate`]. A record is never read without going through `migrate` first.
pub const CURRENT_VERSION: u32 = 2;

/// A saved design: one A2UI surface, and the URLs it applies to.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct Design {
    pub version: u32,
    /// The URL pattern this design is keyed by.
    pub pattern: UrlPattern,
    /// The `createSurface` message to render.
    pub surface: Value,
    /// When it was saved, ISO 8601. Used to break ties between equally specific patterns.
    pub updated_at: String,
}

impl Design {
    /// A new record at the current version.
    #[must_use]
    pub fn new(pattern: UrlPattern, surface: Value, updated_at: &str) -> Self {
        Self {
            version: CURRENT_VERSION,
            pattern,
            surface,
            updated_at: updated_at.to_owned(),
        }
    }
}

/// A record as it comes out of storage, at whatever version it was written.
///
/// Untagged rather than internally tagged on `version`: a v1 record predates the field being
/// meaningful, so the shape itself has to be what identifies it.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(untagged)]
pub enum StoredRecord {
    /// The current shape.
    V2(Design),
    /// The first shape: keyed by an exact URL, with no timestamp.
    V1(DesignV1),
}

/// Version 1 of a saved design: keyed by one exact URL.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct DesignV1 {
    pub version: u32,
    /// The exact URL this design was saved from.
    pub url: String,
    pub surface: Value,
}

/// Why a record could not be read.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum MigrationError {
    /// The record is newer than this build understands.
    FromTheFuture(u32),
}

impl std::fmt::Display for MigrationError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::FromTheFuture(version) => write!(
                f,
                "record is version {version} but this build understands at most {CURRENT_VERSION}"
            ),
        }
    }
}

impl std::error::Error for MigrationError {}

/// Brings a stored record up to [`CURRENT_VERSION`].
///
/// Each step goes from one version to the next and nothing skips ahead, so adding v3 later
/// means writing only the v2-to-v3 step rather than revisiting every older shape.
///
/// # Errors
/// If the record was written by a newer build. Refusing is deliberate: guessing at a shape
/// from the future would quietly corrupt someone's saved design.
pub fn migrate(record: StoredRecord) -> Result<Design, MigrationError> {
    match record {
        StoredRecord::V1(v1) => Ok(migrate_v1_to_v2(v1)),
        StoredRecord::V2(v2) if v2.version > CURRENT_VERSION => {
            Err(MigrationError::FromTheFuture(v2.version))
        }
        StoredRecord::V2(v2) => Ok(v2),
    }
}

/// v1 kept one exact URL; v2 keys by pattern and records when it was saved.
///
/// The exact URL becomes an exact-match pattern, so a migrated design keeps applying to
/// precisely the page it was saved from and no more. Widening it to the origin here would
/// silently restyle pages the user never chose.
fn migrate_v1_to_v2(v1: DesignV1) -> Design {
    Design {
        version: 2,
        pattern: UrlPattern::exact(&v1.url),
        surface: v1.surface,
        // v1 had no timestamp and inventing "now" would make old records sort as the newest.
        updated_at: String::new(),
    }
}

/// A URL glob: literal text with `*` standing for any run of characters.
///
/// Deliberately not a regex. The patterns a user writes are things like
/// `https://bandcamp.com/album/*`, and a glob is both enough for that and impossible to turn
/// into a pathological match.
#[derive(Clone, Debug, Deserialize, Eq, Hash, Ord, PartialEq, PartialOrd, Serialize)]
pub struct UrlPattern(String);

impl UrlPattern {
    /// Wraps a pattern string.
    #[must_use]
    pub fn new(pattern: &str) -> Self {
        Self(pattern.to_owned())
    }

    /// A pattern matching exactly this URL.
    #[must_use]
    pub fn exact(url: &str) -> Self {
        Self(url.to_owned())
    }

    /// The origin-wide pattern for a URL — the fallback F18 asks for.
    ///
    /// Falls back to an exact match for anything that does not parse as `scheme://host/...`,
    /// which is safer than guessing at an origin and applying a design too widely.
    #[must_use]
    pub fn origin_of(url: &str) -> Self {
        match origin(url) {
            Some(origin) => Self(format!("{origin}/*")),
            None => Self::exact(url),
        }
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Whether this pattern applies to `url`.
    #[must_use]
    pub fn matches(&self, url: &str) -> bool {
        glob_matches(&self.0, url)
    }

    /// How specific this pattern is. Higher wins.
    ///
    /// Literal characters are what make a pattern specific, so that is what is counted:
    /// `https://bandcamp.com/album/*` beats `https://bandcamp.com/*`, and both beat `*`.
    #[must_use]
    pub fn specificity(&self) -> usize {
        self.0.chars().filter(|c| *c != '*').count()
    }
}

impl std::fmt::Display for UrlPattern {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

/// The `scheme://host[:port]` of a URL.
fn origin(url: &str) -> Option<&str> {
    let after_scheme = url.find("://")? + 3;
    let end = url[after_scheme..]
        .find('/')
        .map_or(url.len(), |slash| after_scheme + slash);
    Some(&url[..end])
}

/// Glob match where `*` spans any run of characters, including none.
fn glob_matches(pattern: &str, text: &str) -> bool {
    let parts: Vec<&str> = pattern.split('*').collect();
    if parts.len() == 1 {
        return pattern == text;
    }

    let mut rest = text;

    // A pattern not starting with `*` must match from the beginning, and likewise at the end;
    // only the pieces in between are free to float.
    if let Some(first) = parts.first() {
        let Some(stripped) = rest.strip_prefix(first) else {
            return false;
        };
        rest = stripped;
    }
    if let Some(last) = parts.last()
        && parts.len() > 1
    {
        if rest.len() < last.len() || !rest.ends_with(last) {
            return false;
        }
        rest = &rest[..rest.len() - last.len()];
    }

    for middle in &parts[1..parts.len().saturating_sub(1)] {
        if middle.is_empty() {
            continue;
        }
        let Some(at) = rest.find(middle) else {
            return false;
        };
        rest = &rest[at + middle.len()..];
    }
    true
}

/// Picks the saved design that applies to `url`, most specific first (F18).
///
/// Specificity ordering is what makes the origin fallback work as a fallback: a design saved
/// for `https://bandcamp.com/*` applies to every Bandcamp page, and one saved for
/// `https://bandcamp.com/album/*` takes precedence on album pages without the user having to
/// delete the broader one.
#[must_use]
pub fn best_match<'a>(designs: &'a [Design], url: &str) -> Option<&'a Design> {
    designs
        .iter()
        .filter(|design| design.pattern.matches(url))
        // Ties go to whichever was saved more recently, which is the one the user last chose.
        .max_by(|a, b| {
            a.pattern
                .specificity()
                .cmp(&b.pattern.specificity())
                .then_with(|| a.updated_at.cmp(&b.updated_at))
        })
}
