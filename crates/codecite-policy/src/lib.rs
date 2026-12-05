//! Opt-in license policy for codecite manifests: license detection, the
//! license classes a source's `use` can name, and the checks that apply
//! only when the manifest says `[policy] license = true`.

mod license;
mod manifest;

pub use license::{DetectedLicense, detect_license};
pub use manifest::{Detector, LicenseClass, Policy, PolicyError, SourcePolicy};
