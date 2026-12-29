//! jojobot's domain — pure, deterministic, no I/O and no MCP.
//!
//! The bounded contexts below are the assistant's method expressed as a
//! ubiquitous language. Each module is one context: its types and its
//! invariants, so the compiler and the tests hold the method.

pub mod actor;
pub mod app;
pub mod attention;
pub mod challenge;
pub mod clock;
pub mod handle;
pub mod log;
pub mod mailbox;
pub mod memory;
pub mod override_token;
pub mod push;
pub mod recurrence;
pub mod request;
pub mod session;
pub mod teaching;
#[cfg(any(test, feature = "testing"))]
pub mod testing;
pub mod text;
pub mod usage;
pub mod voucher;

/// Declares a unit enum and the words its stored or served form uses.
/// When requested, the variant array follows declaration order.
#[macro_export]
macro_rules! closed_set {
    (
        $(#[$enum_meta:meta])*
        $visibility:vis enum $name:ident {
            $($(#[$variant_meta:meta])* $variant:ident => $word:expr $(=> $other:expr)?),+ $(,)?
        }

        $(#[$word_meta:meta])*
        $word_visibility:vis $($word_method:ident)+;
        $($associated_items:tt)*
    ) => {
        $(#[$enum_meta])*
        $visibility enum $name {
            $($(#[$variant_meta])* $variant),+
        }

        impl $name {
            $(#[$word_meta])*
            $word_visibility $($word_method)+(self) -> &'static str {
                match self {
                    $(Self::$variant => $word),+
                }
            }

            $crate::closed_set!(@associated [$($variant $(=> $other)?),+] $($associated_items)*);
        }
    };
    (@associated [$($variant:ident $(=> $other:expr)?),+] $(#[$meta:meta])* $visibility:vis const $all:ident; $($rest:tt)*) => {
        $(#[$meta])*
        $visibility const $all: [Self; [$(stringify!($variant)),+].len()] = [$(Self::$variant),+];
        $crate::closed_set!(@associated [$($variant $(=> $other)?),+] $($rest)*);
    };
    (@associated [$($variant:ident => $word:expr),+] $(#[$meta:meta])* also $visibility:vis fn $name:ident;) => {
        $(#[$meta])*
        $visibility fn $name(self) -> &'static str {
            match self {
                $(Self::$variant => $word),+
            }
        }
    };
    (@associated [$($variant:ident),+]) => {};
}

#[cfg(test)]
mod closed_set_words_tests;
