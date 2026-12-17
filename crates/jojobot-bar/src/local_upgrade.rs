//! The deployed-store cases that require CI's fixture.
//! Narrow and targeted planning share this rule; boundary and report keep every case.

/// A case needs the fixture when it lives in one of the upgrade gate's fixture modules.
pub fn requires_fixture(name: &str) -> bool {
    name.starts_with("deaths::") || name.starts_with("fixture::")
}
