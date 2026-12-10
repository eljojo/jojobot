//! Economy settings read from the same image for search and write receipts.

use crate::{Jojobot, caller::Caller};

pub(crate) const SETTING_UNREADABLE: &str =
    "Served the normal mode because the token-saving setting could not be read.";

tokio::task_local! {
    pub(crate) static CALL_BUDGET: TokenSaving;
}

pub(crate) fn budget() -> crate::answer::compose::Budget {
    CALL_BUDGET
        .try_with(|setting| setting.budget)
        .unwrap_or_else(|_| crate::answer::compose::Budget::of_setting(false))
}

#[derive(Clone, Copy)]
pub(crate) struct TokenSaving {
    pub(crate) budget: crate::answer::compose::Budget,
    readable: bool,
    #[cfg(test)]
    pub(crate) compositions: Option<&'static std::sync::atomic::AtomicUsize>,
}

impl Jojobot {
    pub(crate) fn call_budget(&self, caller: Option<&Caller>) -> TokenSaving {
        CALL_BUDGET
            .try_with(|setting| *setting)
            .unwrap_or_else(|_| self.token_saving(caller))
    }

    pub(crate) fn token_saving(&self, caller: Option<&Caller>) -> TokenSaving {
        let Some(caller) = caller else {
            return TokenSaving {
                budget: crate::answer::compose::Budget::of_setting(false),
                readable: true,
                #[cfg(test)]
                compositions: None,
            };
        };
        match self.reads.image_field(&caller.bot, "setting_token_saving") {
            Some(value) => TokenSaving {
                budget: crate::answer::compose::Budget::of_setting(value.as_deref() == Some("on")),
                readable: true,
                #[cfg(test)]
                compositions: None,
            },
            None => TokenSaving {
                budget: crate::answer::compose::Budget::of_setting(false),
                readable: false,
                #[cfg(test)]
                compositions: None,
            },
        }
    }
}

impl TokenSaving {
    #[cfg(test)]
    pub(crate) fn with_composition_counter(
        mut self,
        counter: Option<&'static std::sync::atomic::AtomicUsize>,
    ) -> Self {
        self.compositions = counter;
        self
    }

    /// The setting a caller who turned token saving on is served under.
    #[cfg(test)]
    pub(crate) fn on() -> Self {
        Self::with_budget(crate::answer::compose::Budget::of_setting(true))
    }

    #[cfg(test)]
    pub(crate) fn with_budget(budget: crate::answer::compose::Budget) -> Self {
        Self {
            budget,
            readable: true,
            compositions: None,
        }
    }

    pub(crate) fn explain_layers(&self) -> Vec<crate::answer::compose::Layer> {
        if self.readable {
            return Vec::new();
        }
        vec![crate::answer::compose::Layer::core(
            "token_saving",
            serde_json::json!({
                "mode": "normal",
                "setting_read": false,
                "note": SETTING_UNREADABLE
            }),
        )]
    }
}
