//! Observations of store operations and the held State's lock.
//!
//! Only closed operation and site names, outcomes and durations reach observers.
//! No arguments or error text cross this boundary.

use std::sync::{Arc, LazyLock};
use std::time::Duration;

use jojobot_domain::log::watch;
use jojobot_domain::teaching::TeachingError;
use prometheus_client::metrics::family::Family;
use prometheus_client::metrics::histogram::{Histogram, exponential_buckets};

pub type SeamHistogram = Family<[(&'static str, &'static str); 1], Histogram, fn() -> Histogram>;
pub static SEAM_LOCK_HISTOGRAMS: LazyLock<[SeamHistogram; 2]> = LazyLock::new(|| {
    std::array::from_fn(|_| {
        SeamHistogram::new_with_constructor(|| Histogram::new(exponential_buckets(0.001, 2.0, 16)))
    })
});

macro_rules! operations {
    ($name:ident { $($variant:ident => $word:literal,)* }) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub enum $name { $($variant,)* }

        impl $name {
            pub const ALL: &[Self] = &[$(Self::$variant,)*];

            pub fn as_str(self) -> &'static str {
                match self { $(Self::$variant => $word,)* }
            }
        }
    };
}

operations!(TeachingOperation {
    FirstContact => "first_contact",
    FirstContacts => "first_contacts",
    SelectContacts => "select_contacts",
    HasContact => "has_contact",
    Forget => "forget",
    Taught => "taught",
});

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Operation {
    Teachings(TeachingOperation),
    /// An operation over the writer's State: mail, sessions or the request ledger.
    State(watch::Rail, watch::Operation),
}

impl Operation {
    pub fn rail(self) -> &'static str {
        match self {
            Self::Teachings(_) => "teachings",
            Self::State(rail, _) => rail.as_str(),
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Teachings(operation) => operation.as_str(),
            Self::State(_, operation) => operation.as_str(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    Ok,
    Refused,
    StoreError,
}

impl Outcome {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Ok => "ok",
            Self::Refused => "refused",
            Self::StoreError => "store_error",
        }
    }
}

/// An observer cannot return a failure to the operation it watches, and must
/// perform no store calls of its own.
pub trait Observer: Send + Sync {
    fn finished(&self, operation: Operation, outcome: Outcome, elapsed: Duration);
}

#[derive(Clone, Default)]
pub struct Observation(Option<Arc<dyn Observer>>);

impl Observation {
    pub fn new(observer: Arc<dyn Observer>) -> Self {
        Self(Some(observer))
    }

    /// The watcher for the handles that serve from the writer's State.
    pub fn watched(&self) -> watch::Watched {
        self.0
            .as_ref()
            .map_or_else(watch::Watched::default, |observer| {
                watch::Watched::by(Arc::new(Told(observer.clone())))
            })
    }

    pub fn teachings(
        &self,
        inner: Arc<dyn jojobot_domain::teaching::Teachings>,
    ) -> Arc<dyn jojobot_domain::teaching::Teachings> {
        match &self.0 {
            Some(observer) => Arc::new(Observed {
                inner,
                observer: observer.clone(),
            }),
            None => inner,
        }
    }
}

/// The State's watcher, told on as a store operation.
struct Told(Arc<dyn Observer>);

impl watch::Watch for Told {
    fn ended(
        &self,
        rail: watch::Rail,
        operation: watch::Operation,
        end: watch::End,
        elapsed: Duration,
    ) {
        let outcome = match end {
            watch::End::Ok => Outcome::Ok,
            watch::End::Refused => Outcome::Refused,
            watch::End::StoreError => Outcome::StoreError,
        };
        self.0
            .finished(Operation::State(rail, operation), outcome, elapsed);
    }
}

mod teachings;

struct Observed<T: ?Sized> {
    inner: Arc<T>,
    observer: Arc<dyn Observer>,
}

/// Whether an error of the teachings is the store's, as [`watch::End`] tells it for the State.
fn is_store_error(error: &TeachingError) -> bool {
    !matches!(error, TeachingError::Refused(_))
}

impl<T: ?Sized> Observed<T> {
    async fn result<R>(
        &self,
        operation: Operation,
        future: impl std::future::Future<Output = Result<R, TeachingError>>,
    ) -> Result<R, TeachingError> {
        let started = std::time::Instant::now();
        let result = future.await;
        let outcome = match &result {
            Ok(_) => Outcome::Ok,
            Err(error) if is_store_error(error) => Outcome::StoreError,
            Err(_) => Outcome::Refused,
        };
        self.observer
            .finished(operation, outcome, started.elapsed());
        result
    }
}

#[cfg(test)]
mod tests {
    use super::{TeachingError, is_store_error};

    /// An outcome nobody can tell and a write that collided are store errors on the
    /// teachings rail, as on the others.
    #[test]
    fn an_unknown_outcome_and_a_conflict_are_store_errors_and_a_refusal_is_not() {
        assert!(is_store_error(&TeachingError::Indeterminate));
        assert!(is_store_error(&TeachingError::Conflict));
        assert!(is_store_error(&TeachingError::Store(
            "the pool is closed".into()
        )));
        assert!(!is_store_error(&TeachingError::Refused("check".into())));
    }
}
