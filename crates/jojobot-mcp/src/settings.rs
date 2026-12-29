//! Economy settings read from the same image for search and write receipts.

use crate::{Jojobot, caller::Caller};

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
        let held = |caller: &Caller| self.reads.image_field(&caller.bot, "setting_token_saving");
        let on = caller.and_then(held).flatten().as_deref() == Some("on");
        TokenSaving {
            budget: crate::answer::compose::Budget::of_setting(on),
            #[cfg(test)]
            compositions: None,
        }
    }
}

#[cfg(test)]
pub(crate) mod testing;
