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

#[cfg(test)]
pub(crate) mod testing;
