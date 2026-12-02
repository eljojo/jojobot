//! Session adapters and the test-only historical memory harness.
pub mod claims_view;
pub mod sessions;
#[cfg(any(test, feature = "testing"))]
mod testing;
mod uncertain;
#[cfg(any(test, feature = "testing"))]
pub use testing::Folded;
