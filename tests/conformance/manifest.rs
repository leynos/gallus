//! The corpus manifest: pin identity, informational runtime, and seal.
//!
//! The manifest records two kinds of fact. The *enforced* identity decides
//! whether an oracle run is the pinned oracle: the Java feature release, the
//! effective Galen properties, locale, time zone, encoding, section filter,
//! and the digests of the class path and adapter sources. The *informational*
//! runtime records the full Java version and vendor so a human can reproduce
//! the run, but a quarterly patch update does not break verification.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::{classify::Header, domain::BatchFailure};

/// The corpus format version.
pub(crate) const CORPUS_FORMAT: &str = "gallus.oracle-corpus/1";
/// The adapter protocol version.
pub(crate) const PROTOCOL_VERSION: &str = "gallus.oracle-protocol/1";
/// The compatibility profile name.
pub(crate) const PROFILE: &str = "galen-core-v1";
/// The pinned Galen commit named by the design.
pub(crate) const GALEN_COMMIT: &str = "6c7dc1f11d097e6aa49c45d6a77ee688741657a4";
/// The executable form of the pin.
pub(crate) const GALEN_ARTIFACT: &str = "com.galenframework:galen-core:2.4.4";
/// The Galen artefact version.
pub(crate) const GALEN_VERSION: &str = "2.4.4";
/// The enforced Java feature release.
pub(crate) const JAVA_FEATURE_RELEASE: u32 = 21;

/// The enforced oracle identity.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct OraclePin {
    /// The design's source pin.
    pub(crate) galen_commit: String,
    /// The executable artefact coordinates.
    pub(crate) galen_artifact: String,
    /// The adapter protocol version.
    pub(crate) protocol: String,
    /// The Galen artefact version.
    pub(crate) galen_version: String,
    /// The enforced Java feature release.
    pub(crate) java_feature: u32,
    /// Aggregate digest of the verified class path.
    pub(crate) classpath_sha256: String,
    /// Aggregate digest of the tracked adapter sources.
    pub(crate) adapter_sha256: String,
    /// Digest of the committed jar checksum list.
    pub(crate) sha256sums_sha256: String,
    /// The enforced effective Galen properties.
    pub(crate) properties: BTreeMap<String, String>,
    /// The enforced locale.
    pub(crate) locale: String,
    /// The enforced time zone.
    pub(crate) time_zone: String,
    /// The enforced encoding.
    pub(crate) encoding: String,
    /// The enforced section filter, empty for this profile.
    pub(crate) section_filter: String,
}

impl OraclePin {
    /// Builds the pin with the values this task enforces.
    #[must_use]
    pub(crate) fn enforced(
        classpath_sha256: String,
        adapter_sha256: String,
        sha256sums_sha256: String,
    ) -> Self {
        let mut properties = BTreeMap::new();
        properties.insert("galen.range.approximation".to_owned(), "2".to_owned());
        properties.insert("galen.spec.global.visibility".to_owned(), "true".to_owned());
        Self {
            galen_commit: GALEN_COMMIT.to_owned(),
            galen_artifact: GALEN_ARTIFACT.to_owned(),
            protocol: PROTOCOL_VERSION.to_owned(),
            galen_version: GALEN_VERSION.to_owned(),
            java_feature: JAVA_FEATURE_RELEASE,
            classpath_sha256,
            adapter_sha256,
            sha256sums_sha256,
            properties,
            locale: "en_GB".to_owned(),
            time_zone: "UTC".to_owned(),
            encoding: "UTF-8".to_owned(),
            section_filter: String::new(),
        }
    }

    /// Checks a response header against the enforced identity.
    pub(crate) fn check_header(&self, header: &Header) -> Result<(), BatchFailure> {
        ensure("protocol", &self.protocol, &header.protocol)?;
        ensure("galen version", &self.galen_version, &header.galen_version)?;
        ensure(
            "Java feature release",
            &self.java_feature.to_string(),
            &header.java_feature.to_string(),
        )?;
        ensure("locale", &self.locale, &header.locale)?;
        ensure("time zone", &self.time_zone, &header.time_zone)?;
        ensure("encoding", &self.encoding, &header.encoding)?;
        ensure(
            "section filter",
            &self.section_filter,
            &header.section_filter,
        )?;
        if self.properties != header.properties {
            return Err(BatchFailure::PinMismatch(format!(
                "effective properties are {:?}, expected {:?}",
                header.properties, self.properties
            )));
        }
        Ok(())
    }
}

fn ensure(field: &str, expected: &str, actual: &str) -> Result<(), BatchFailure> {
    if expected == actual {
        Ok(())
    } else {
        Err(BatchFailure::PinMismatch(format!(
            "{field} is {actual:?}, expected {expected:?}"
        )))
    }
}

/// Informational runtime details, not enforced.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct RuntimeInfo {
    /// The full Java version.
    pub(crate) version: String,
    /// The Java vendor.
    pub(crate) vendor: String,
}

impl RuntimeInfo {
    /// Captures the runtime details from a response header.
    #[must_use]
    pub(crate) fn from_header(header: &Header) -> Self {
        Self {
            version: header.java_version.clone(),
            vendor: header.java_vendor.clone(),
        }
    }
}

/// The corpus manifest.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Manifest {
    /// The corpus format version.
    pub(crate) format: String,
    /// The profile name.
    pub(crate) profile: String,
    /// The enforced oracle identity.
    pub(crate) oracle: OraclePin,
    /// The informational runtime.
    pub(crate) runtime: RuntimeInfo,
    /// The digest of every case file and expected file, keyed by relative path.
    pub(crate) seal: BTreeMap<String, String>,
}

/// Returns the lowercase hexadecimal SHA-256 of some bytes.
#[must_use]
pub(crate) fn sha256_hex(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    let digest = Sha256::digest(bytes);
    let mut hex = String::with_capacity(digest.len() * 2);
    for byte in digest {
        let _ignored = write!(hex, "{byte:02x}");
    }
    hex
}

/// Returns the aggregate digest of a named file set.
///
/// Each entry contributes `name`, a NUL byte, its digest, and a newline, in
/// name order. The result therefore changes when a file is added, removed, or
/// altered, whatever order the filesystem lists them in.
#[must_use]
pub(crate) fn aggregate_digest(entries: &[(String, String)]) -> String {
    use std::fmt::Write as _;
    let mut sorted = entries.to_vec();
    sorted.sort_by(|left, right| left.0.cmp(&right.0));
    let mut input = String::new();
    for (name, digest) in sorted {
        let _ignored = writeln!(input, "{name}\0{digest}");
    }
    sha256_hex(input.as_bytes())
}

#[cfg(test)]
mod tests {
    //! Header identity tests for the pinned oracle.

    use super::{JAVA_FEATURE_RELEASE, OraclePin};
    use crate::{classify::Header, domain::BatchFailure};

    fn pin() -> OraclePin {
        OraclePin::enforced(
            "class-path".to_owned(),
            "adapter".to_owned(),
            "checksums".to_owned(),
        )
    }

    fn header(pin: &OraclePin) -> Header {
        Header {
            protocol: pin.protocol.clone(),
            galen_version: pin.galen_version.clone(),
            java_feature: JAVA_FEATURE_RELEASE,
            java_version: "21.0.13.1".to_owned(),
            java_vendor: "Red Hat, Inc.".to_owned(),
            properties: pin.properties.clone(),
            locale: pin.locale.clone(),
            time_zone: pin.time_zone.clone(),
            encoding: pin.encoding.clone(),
            section_filter: pin.section_filter.clone(),
        }
    }

    #[test]
    fn a_matching_header_is_accepted() {
        let pin = pin();
        assert!(
            pin.check_header(&header(&pin)).is_ok(),
            "a header echoing the enforced identity should be accepted"
        );
    }

    #[test]
    fn each_enforced_header_field_is_checked() {
        let pin = pin();
        let mut mismatches = Vec::new();
        let mut protocol = header(&pin);
        protocol.protocol = "gallus.oracle-protocol/2".to_owned();
        mismatches.push(("protocol", protocol));
        let mut galen = header(&pin);
        galen.galen_version = "2.4.5".to_owned();
        mismatches.push(("galen version", galen));
        let mut java = header(&pin);
        java.java_feature = JAVA_FEATURE_RELEASE + 1;
        mismatches.push(("Java feature release", java));
        let mut locale = header(&pin);
        locale.locale = "en-US".to_owned();
        mismatches.push(("locale", locale));
        let mut zone = header(&pin);
        zone.time_zone = "Europe/London".to_owned();
        mismatches.push(("time zone", zone));
        let mut encoding = header(&pin);
        encoding.encoding = "UTF-16".to_owned();
        mismatches.push(("encoding", encoding));
        let mut filter = header(&pin);
        filter.section_filter = "Main".to_owned();
        mismatches.push(("section filter", filter));
        let mut properties = header(&pin);
        properties
            .properties
            .insert("galen.range.approximation".to_owned(), "5".to_owned());
        mismatches.push(("properties", properties));
        for (field, header) in mismatches {
            assert!(
                matches!(pin.check_header(&header), Err(BatchFailure::PinMismatch(_))),
                "a {field} mismatch must be a pin mismatch"
            );
        }
    }
}
