//! Observations of store operations and the held State's lock.
//!
//! Only closed operation and site names, outcomes and durations reach observers.
//! No arguments or error text cross this boundary.

use std::sync::LazyLock;

use prometheus_client::metrics::family::Family;
use prometheus_client::metrics::histogram::{Histogram, exponential_buckets};

pub type SeamHistogram = Family<[(&'static str, &'static str); 1], Histogram, fn() -> Histogram>;
pub static SEAM_LOCK_HISTOGRAMS: LazyLock<[SeamHistogram; 2]> = LazyLock::new(|| {
    std::array::from_fn(|_| {
        SeamHistogram::new_with_constructor(|| Histogram::new(exponential_buckets(0.001, 2.0, 16)))
    })
});
