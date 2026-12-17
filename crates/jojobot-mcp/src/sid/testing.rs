//! Test-only items moved out of the product file; compiled only where the file's gate is on.

use super::*;

impl Minted {
    /// **The key**, for the tests that call a verb as the run they minted.
    pub(crate) fn as_str(&self) -> &str {
        &self.key
    }
}

impl std::fmt::Display for Minted {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.key)
    }
}

impl SessionRegistry {
    /// How many gate slots the registry holds. Test only: it is what shows that a
    /// value which opens nothing leaves no slot behind.
    pub(crate) fn gates_held(&self) -> usize {
        self.gates.lock().expect("the gate map is poisoned").len()
    }

    /// A run already on a card, for the tests that need to name one particular
    /// run: what a restart rebuilds off the board.
    pub fn mint_on_card(&self, bot: &EntityId, card: SessionId) -> Minted {
        let run = self.mint(bot).expect("a free name");
        self.attach_card(&run.name, card);
        run
    }
}
