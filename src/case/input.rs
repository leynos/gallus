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
    ///
    /// # Parameters
    ///
    /// - `value`: the requested device pixel ratio.
    ///
    /// # Returns
    ///
    /// The admitted ratio, or `None` when it is non-finite, not positive, or
    /// above [`MAX_DPR`].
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
    ///
    /// # Returns
    ///
    /// The admitted positive finite ratio.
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
    ///
    /// # Parameters
    ///
    /// - `width`: the layout viewport width in CSS pixels.
    /// - `height`: the layout viewport height in CSS pixels.
    /// - `dpr`: an already admitted device pixel ratio.
    ///
    /// # Returns
    ///
    /// The viewport, or `None` when either dimension is zero or above
    /// [`MAX_VIEWPORT_DIMENSION`].
    #[must_use]
    pub const fn new(width: u32, height: u32, dpr: Dpr) -> Option<Self> {
        if is_dimension(width) && is_dimension(height) {
            Some(Self { width, height, dpr })
        } else {
            None
        }
    }

    /// Returns the width.
    ///
    /// # Returns
    ///
    /// The admitted layout width in CSS pixels.
    #[must_use]
    pub const fn width(self) -> u32 { self.width }

    /// Returns the height.
    ///
    /// # Returns
    ///
    /// The admitted layout height in CSS pixels.
    #[must_use]
    pub const fn height(self) -> u32 { self.height }

    /// Returns the device pixel ratio.
    ///
    /// # Returns
    ///
    /// The admitted device pixel ratio.
    #[must_use]
    pub const fn dpr(self) -> Dpr { self.dpr }
}

/// A validated CSS selector.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Selector(String);

impl Selector {
    /// Admits a non-empty selector without control characters.
    ///
    /// # Parameters
    ///
    /// - `value`: the CSS selector text.
    ///
    /// # Returns
    ///
    /// The validated selector, or `None` when it is empty, above
    /// [`MAX_SELECTOR_BYTES`], or contains a control character.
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
    ///
    /// # Returns
    ///
    /// The validated selector text.
    #[must_use]
    pub fn as_str(&self) -> &str { &self.0 }
}

/// A structurally validated absolute HTTP(S) URL without user information.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Url(String);

impl Url {
    /// Admits a bounded absolute HTTP(S) URL in the profile's structural form.
    ///
    /// # Parameters
    ///
    /// - `value`: the complete URL, at most [`MAX_URL_BYTES`] bytes.
    ///
    /// # Returns
    ///
    /// The validated URL, or `None` when it exceeds [`MAX_URL_BYTES`], contains
    /// whitespace or control characters, does not start with `http://` or
    /// `https://`, has an empty authority or user information, has an empty
    /// host or a colon in an unbracketed host, or has a malformed port or
    /// bracketed authority. Host syntax beyond these structural checks,
    /// including whether a bracketed host is a valid IP literal, is not
    /// validated here.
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
    ///
    /// # Returns
    ///
    /// The validated URL text.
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
    if let Some(literal) = authority.strip_prefix('[') {
        return bracketed_host_port(literal);
    }
    let (host, port) = authority
        .rsplit_once(':')
        .map_or((authority, None), |(host, port)| (host, Some(port)));
    // An unbracketed host is a DNS name or IPv4 literal, neither of which
    // contains a colon; a second colon means the authority was malformed.
    !host.is_empty() && !host.contains(':') && port.is_none_or(is_port)
}

/// Checks a bracketed host literal and its optional port.
///
/// A bracketed IPv6 literal is not split at its internal colons: its port, when
/// present, follows the closing bracket. An unterminated bracket is not an
/// admitted host.
fn bracketed_host_port(literal: &str) -> bool {
    let Some((host, remainder)) = literal.split_once(']') else {
        return false;
    };
    !host.is_empty()
        && match remainder {
            "" => true,
            _ => remainder.strip_prefix(':').is_some_and(is_port),
        }
}

/// Reports whether `port` is decimal digits within the 16-bit port range.
///
/// A malformed port would otherwise be forwarded verbatim to the browser, so it
/// is rejected here with the same error as any other invalid URL.
fn is_port(port: &str) -> bool {
    !port.is_empty()
        && port.bytes().all(|byte| byte.is_ascii_digit())
        && port.parse::<u16>().is_ok()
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
    ///
    /// # Parameters
    ///
    /// - `url`: an admitted scenario URL.
    /// - `ready_selector`: the selector the page's readiness marker matches.
    /// - `fixture_id`: the fixture identifier, at most 256 bytes.
    /// - `app_revision`: the application revision, at most 256 bytes.
    ///
    /// # Returns
    ///
    /// The scenario, or `None` when either identity string is empty or too long.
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
    ///
    /// # Returns
    ///
    /// The admitted scenario URL.
    #[must_use]
    pub const fn url(&self) -> &Url { &self.url }

    /// Returns the readiness selector.
    ///
    /// # Returns
    ///
    /// The selector that identifies the page's readiness marker.
    #[must_use]
    pub const fn ready_selector(&self) -> &Selector { &self.ready_selector }

    /// Returns the fixture identifier.
    ///
    /// # Returns
    ///
    /// The non-empty bounded fixture identifier.
    #[must_use]
    pub fn fixture_id(&self) -> &str { &self.fixture_id }

    /// Returns the application revision.
    ///
    /// # Returns
    ///
    /// The non-empty bounded application revision.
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
