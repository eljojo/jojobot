//! Observations of store operations and the held State's lock.
//!
//! Only closed operation and site names, outcomes and durations reach observers.
//! No arguments or error text cross this boundary.

use std::sync::{Arc, LazyLock};
use std::time::Duration;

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
}

impl Operation {
    pub fn rail(self) -> &'static str {
        match self {
            Self::Teachings(_) => "teachings",
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Teachings(operation) => operation.as_str(),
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

mod teachings;

struct Observed<T: ?Sized> {
    inner: Arc<T>,
    observer: Arc<dyn Observer>,
}

trait StoreFailure {
    fn is_store_error(&self) -> bool;
}

macro_rules! store_failures {
    ($($error:ty),* $(,)?) => {
        $(impl StoreFailure for $error {
            fn is_store_error(&self) -> bool {
                matches!(self, Self::Store(_))
            }
        })*
    };
}

store_failures!(
    jojobot_domain::mailbox::MailboxError,
    jojobot_domain::session::SessionError,
    jojobot_domain::teaching::TeachingError,
    jojobot_domain::request::RequestError,
);

impl<T: ?Sized> Observed<T> {
    async fn result<R, E: StoreFailure>(
        &self,
        operation: Operation,
        future: impl std::future::Future<Output = Result<R, E>>,
    ) -> Result<R, E> {
        let started = std::time::Instant::now();
        let result = future.await;
        let outcome = match &result {
            Ok(_) => Outcome::Ok,
            Err(error) if error.is_store_error() => Outcome::StoreError,
            Err(_) => Outcome::Refused,
        };
        self.observer
            .finished(operation, outcome, started.elapsed());
        result
    }
}
