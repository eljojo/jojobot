//! The test-only historical memory harness.
#[cfg(any(test, feature = "testing"))]
mod testing;
mod uncertain;
#[cfg(any(test, feature = "testing"))]
pub use testing::Folded;
