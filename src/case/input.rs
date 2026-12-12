//! Validated case inputs and viewport configuration.
//!
//! Constructors reject empty names, control characters, user-information URLs,
//! non-finite scales, and dimensions outside the declared bounds before any
//! browser starts.

use std::fmt;

use crate::contract::Contract;

/// The largest accepted scenario URL in bytes.
pub const MAX_URL_BYTES: usize = 2048;
/// The largest accepted selector in bytes.
pub const MAX_SELECTOR_BYTES: usize = 512;
/// The largest admitted device pixel ratio.
pub const MAX_DPR: f64 = 8.0;
/// The largest admitted layout viewport dimension.
pub const MAX_VIEWPORT_DIMENSION: u32 = 16_384;

const fn is_dimension(value: u32) -> bool { value > 0 && value <= MAX_VIEWPORT_DIMENSION }

const fn is_identity(value: &str) -> bool { !value.is_empty() && value.len() <= 256 }

/// A positive, finite device pixel ratio.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Dpr(f64);

impl Dpr {
    /// Admits a finite ratio in `(0, MAX_DPR]`.
    #[must_use]
    pub fn new(value: f64) -> Option<Self> {
        if !value.is_finite() {
            return None;
        }
        if value <= 0.0 || value > MAX_DPR {
            None
        } else {
            Some(Self(value))
        }
    }

    /// Returns the ratio.
    #[must_use]
    pub const fn get(self) -> f64 { self.0 }
}

impl fmt::Display for Dpr {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}", self.0)
    }
}

/// The requested layout viewport and device pixel ratio.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Viewport {
    width: u32,
    height: u32,
    dpr: Dpr,
}

impl Viewport {
    /// Admits a viewport with positive bounded dimensions and scale.
    #[must_use]
    pub const fn new(width: u32, height: u32, dpr: Dpr) -> Option<Self> {
        if is_dimension(width) && is_dimension(height) {
            Some(Self { width, height, dpr })
        } else {
            None
        }
    }

    /// Returns the width.
    #[must_use]
    pub const fn width(self) -> u32 { self.width }

    /// Returns the height.
    #[must_use]
    pub const fn height(self) -> u32 { self.height }

    /// Returns the device pixel ratio.
    #[must_use]
    pub const fn dpr(self) -> Dpr { self.dpr }
}

/// A validated CSS selector.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Selector(String);

impl Selector {
    /// Admits a non-empty selector without control characters.
    #[must_use]
    pub fn new(value: impl Into<String>) -> Option<Self> {
        let text = value.into();
        if text.is_empty() || text.len() > MAX_SELECTOR_BYTES {
            return None;
        }
        if text.chars().any(char::is_control) {
            None
        } else {
            Some(Self(text))
        }
    }

    /// Returns the selector.
    #[must_use]
    pub fn as_str(&self) -> &str { &self.0 }
}

/// A validated absolute HTTP(S) URL without user information.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Url(String);

impl Url {
    /// Admits an absolute HTTP(S) URL with no user information.
    #[must_use]
    pub fn new(value: impl Into<String>) -> Option<Self> {
        let text = value.into();
        if text.len() > MAX_URL_BYTES || has_forbidden_characters(&text) {
            return None;
        }
        let rest = text
            .strip_prefix("http://")
            .or_else(|| text.strip_prefix("https://"))?;
        if !has_valid_authority(rest) {
            return None;
        }
        Some(Self(text))
    }

    /// Returns the URL.
    #[must_use]
    pub fn as_str(&self) -> &str { &self.0 }
}

fn has_forbidden_characters(text: &str) -> bool {
    text.chars()
        .any(|character| character.is_control() || character.is_whitespace())
}

fn has_valid_authority(rest: &str) -> bool {
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    if authority.is_empty() || authority.contains('@') {
        return false;
    }
    let host = authority
        .rsplit_once(':')
        .map_or(authority, |(host, _port)| host);
    !host.is_empty()
}

/// A scenario under test.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Scenario {
    url: Url,
    ready_selector: Selector,
    fixture_id: String,
    app_revision: String,
}

impl Scenario {
    /// Builds a scenario from validated parts.
    #[must_use]
    pub fn new(
        url: Url,
        ready_selector: Selector,
        fixture_id: impl Into<String>,
        app_revision: impl Into<String>,
    ) -> Option<Self> {
        let fixture = fixture_id.into();
        let revision = app_revision.into();
        if !is_identity(&fixture) || !is_identity(&revision) {
            return None;
        }
        Some(Self {
            url,
            ready_selector,
            fixture_id: fixture,
            app_revision: revision,
        })
    }

    /// Returns the URL.
    #[must_use]
    pub const fn url(&self) -> &Url { &self.url }

    /// Returns the readiness selector.
    #[must_use]
    pub const fn ready_selector(&self) -> &Selector { &self.ready_selector }

    /// Returns the fixture identifier.
    #[must_use]
    pub fn fixture_id(&self) -> &str { &self.fixture_id }

    /// Returns the application revision.
    #[must_use]
    pub fn app_revision(&self) -> &str { &self.app_revision }
}

/// One case's immutable inputs.
pub struct CaseRequest<'a> {
    /// The compiled contract.
    pub contract: &'a Contract,
    /// The scenario.
    pub scenario: &'a Scenario,
    /// The requested viewport.
    pub viewport: Viewport,
}
