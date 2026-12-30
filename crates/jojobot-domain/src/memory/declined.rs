//! **What jojobot declines, whole, where the rule is decided.** One value says the word a caller
//! branches on, what the call named, why, what to do now, and what the caller needs to do it. The
//! edge writes it out and adds nothing but whether anything ran.

use super::Fact;
use super::guard::EntityMatch;
use FixBy::{Change, Person, Retry};

/// **Every word a refusal of a rule wears, and who fixes it.** A meter counts by them, so a word is
/// listed here before it is used.
pub const DECLINED_CODES: &[(&str, FixBy)] = &[
    ("AlreadyArchived", Change),
    ("AlreadyMerged", Change),
    ("AlreadyProcessed", Change),
    ("AlreadyRetracted", Change),
    ("AlreadySuperseded", Change),
    ("AppClaimRewritten", Change),
    ("ArchiveWouldUnseatTheOperator", Change),
    ("AskedByName", Change),
    ("BootTooHeavy", Change),
    ("BreaksFit", Change),
    ("BreaksSchedule", Change),
    ("BreaksType", Change),
    ("CannotSupersede", Change),
    ("ChallengeIssued", Change),
    ("ChartCycle", Change),
    ("ClaimTooLarge", Change),
    ("Closed", Change),
    ("Declared", Change),
    ("DocumentKeepsItsKind", Change),
    ("DocumentMergedWithAThing", Change),
    ("FormerNameOfABot", Change),
    ("HandleDeclined", Change),
    ("HandleMoved", Change),
    ("InvalidEntry", Change),
    ("InvalidMessage", Change),
    ("InvalidMessageId", Change),
    ("KeyInOtherBag", Change),
    ("KeyNotYours", Change),
    ("MailboxRenameWouldChangeWhoMayRead", Change),
    ("MembersBreakNumbering", Change),
    ("MergeCarriesGuardedKeys", Change),
    ("MergeIntoDescendant", Change),
    ("MergeOverfillsRoom", Change),
    ("MergeThoughtTooLong", Change),
    ("MergeWouldChangeWhoMayReadMail", Change),
    ("MergeWouldUnseatTheOperator", Change),
    ("MoveUnderDescendant", Change),
    ("NoEntries", Change),
    ("NoReader", Change),
    ("NoSuchView", Change),
    ("NotArchived", Change),
    ("NotRetractable", Change),
    ("NotYourMessage", Change),
    ("NotYours", Change),
    ("NothingToMerge", Change),
    ("NothingToRename", Change),
    ("NumberFreed", Change),
    ("NumberRetired", Change),
    ("NumberTaken", Change),
    ("OverCapacity", Change),
    ("PrivateBox", Change),
    ("Quarantined", Person),
    ("QuarantinedOnPurpose", Person),
    ("ReceiptWithoutSettling", Change),
    ("RefusalForFoldMoves", Change),
    ("RemapsShippedWord", Change),
    ("RenameWouldUnseatTheOperator", Change),
    ("RepeatsShipped", Change),
    ("RetypeCarriesGuardedKeys", Change),
    ("RoleFieldGuarded", Change),
    ("RoleNotHeld", Change),
    ("RoleTaken", Retry),
    ("RoomFull", Change),
    ("SeatsFull", Change),
    ("SettingsRecordStays", Change),
    ("ShippedBotKeepsItsHandle", Change),
    ("ShippedType", Change),
    ("StaleRevision", Retry),
    ("SubjectDeclined", Change),
    ("SuppliedHandle", Change),
    ("TestimonyRewritten", Change),
    ("TextEditMatches", Change),
    ("ThingTooLarge", Change),
    ("ThoughtTooLong", Change),
    ("UnconfirmedPromotion", Person),
    ("UnknownFact", Change),
    ("UnknownMessage", Change),
    ("UnknownSession", Change),
    ("UnreceiptedSettling", Change),
    ("UnsourcedObservation", Change),
    ("UnstatedProvenance", Change),
    ("ViewNarrowsNothing", Change),
    ("VoucherIssued", Change),
    ("WeekOfUsageWritten", Change),
];

crate::closed_set! {
    /// **Who fixes a refusal.** Without it a caller retries for ever what will never change, or gives
    /// up on what would have passed.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum FixBy {
        /// The same call may succeed.
        Retry => "retry",
        /// The call has to change, and the refusal says how.
        Change => "change",
        /// Stored damage, or a decision only a person can make.
        Person => "person",
    }

    /// The word on the wire.
    pub fn as_token;
}

impl FixBy {
    /// The key the word is served under. It sorts ahead of `how_to_proceed`, so the word is read
    /// before the prose.
    pub const KEY: &'static str = "fix_by";
}

/// What a refusal hands the caller, so that acting on it costs no second read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Shown {
    Count(usize),
    Word(String),
    Words(Vec<String>),
    /// Claims, each with its address and its words.
    Claims(Vec<Fact>),
    /// The things nearest to a name that names nothing.
    Nearest(Vec<EntityMatch>),
    /// Parts with their sizes in characters.
    Sizes(Vec<(String, usize)>),
    /// What only the log is told: it is for the person who repairs the record.
    Logged(String),
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{say}")]
pub struct Declined {
    pub code: &'static str,
    pub fix_by: FixBy,
    /// What the call named.
    pub about: String,
    pub say: String,
    pub shown: Vec<(&'static str, Shown)>,
}

pub fn decline(code: &'static str, about: impl ToString, say: impl Into<String>) -> Box<Declined> {
    let listed = DECLINED_CODES.iter().find(|(listed, _)| *listed == code);
    let (code, fix_by) = *listed.unwrap_or_else(|| panic!("'{code}' is not listed"));
    Box::new(Declined {
        code,
        fix_by,
        about: about.to_string(),
        say: say.into(),
        shown: Vec::new(),
    })
}

impl Declined {
    pub fn fixed_by(mut self: Box<Self>, fix_by: FixBy) -> Box<Self> {
        self.fix_by = fix_by;
        self
    }

    pub fn showing(mut self: Box<Self>, key: &'static str, what: Shown) -> Box<Self> {
        self.shown.push((key, what));
        self
    }
}
