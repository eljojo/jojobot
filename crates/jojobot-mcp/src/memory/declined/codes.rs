use jojobot_domain::memory::MemoryError;
use rmcp::model::ErrorCode;

use crate::answer::FixBy;

/// The call itself has to change.
const CHANGE: Option<FixBy> = Some(FixBy::Change);
/// Damage, or a decision only a person can make.
const PERSON: Option<FixBy> = Some(FixBy::Person);
/// The same call may get past it.
const RETRY: Option<FixBy> = Some(FixBy::Retry);
/// Not a refusal: the write landed, or whether it landed is not known.
const LANDED_OR_UNKNOWN: Option<FixBy> = None;
/// The error inside says the word, and the two readers of the table ask that error.
const CARRIED: Option<FixBy> = None;
/// A mistake in the call.
const CLIENT: ErrorCode = ErrorCode::INVALID_PARAMS;
/// A failure on this side of the call.
const SERVER: ErrorCode = ErrorCode::INTERNAL_ERROR;

// **Each memory refusal once**: its stable code, the word that says who fixes it, and the
// side a protocol error puts it on. A kind added to the error with no row does not compile.
crate::answer::lane_refusal_codes! {
memory_refusal_code, MEMORY_REFUSAL_CODES, memory_lane, MemoryError;
    LookupFailed(..) => CARRIED, SERVER;
    // A verb that can be blocked answers a block, so no caller meets this as an error.
    Blocked { .. } => CHANGE, CLIENT;
    HandleDeclined { .. } => CHANGE, CLIENT;
    RenameWouldUnseatTheOperator { .. } => CHANGE, CLIENT;
    MailboxRenameWouldChangeWhoMayRead { .. } => CHANGE, CLIENT;
    MailboxRenameWouldCollide { .. } => CHANGE, CLIENT;
    MailboxRead(..) => CARRIED, SERVER;
    Indeterminate => LANDED_OR_UNKNOWN, SERVER;
    InvalidFact(..) => CHANGE, CLIENT;
    InvalidSubject(..) => CHANGE, CLIENT;
    WeekOfUsageWritten(..) => CHANGE, CLIENT;
    // A kind set nothing re-reads.
    KindsNeverLoaded { .. } => PERSON, CLIENT;
    InvalidAddress(..) => CHANGE, CLIENT;
    InvalidEntity(..) => CHANGE, CLIENT;
    InvalidEdge(..) => CHANGE, CLIENT;
    InvalidQuery(..) => CHANGE, CLIENT;
    InvalidType(..) => CHANGE, CLIENT;
    ShippedType { .. } => CHANGE, CLIENT;
    RefusalForFoldMoves { .. } => CHANGE, CLIENT;
    RepeatsShipped => CHANGE, CLIENT;
    BreaksFit { .. } => CHANGE, CLIENT;
    UnmetNeeds { .. } => CHANGE, CLIENT;
    BreaksSchedule { .. } => CHANGE, CLIENT;
    ViewNarrowsNothing { .. } => CHANGE, CLIENT;
    NumberTaken { .. } => CHANGE, CLIENT;
    NumberRetired { .. } => CHANGE, CLIENT;
    NumberFreed { .. } => CHANGE, CLIENT;
    MembersBreakNumbering { .. } => CHANGE, CLIENT;
    NotANumber { .. } => CHANGE, CLIENT;
    BootTooHeavy { .. } => CHANGE, CLIENT;
    ClaimTooLarge { .. } => CHANGE, CLIENT;
    ThingTooLarge { .. } => CHANGE, CLIENT;
    BreaksType { .. } => CHANGE, CLIENT;
    RemapsShippedWord { .. } => CHANGE, CLIENT;
    UnknownFact { .. } => CHANGE, CLIENT;
    TextChangedWhileEditing { .. } => RETRY, CLIENT;
    // The words do not occur once in the text: the call has to name them differently.
    TextEditMatches { .. } => CHANGE, CLIENT;
    // The claim moved on after the caller read it: read it again, then send the
    // edit against the revision now current.
    StaleRevision { .. } => RETRY, CLIENT;
    NotYours { .. } => CHANGE, CLIENT;
    RoomFull { .. } => CHANGE, CLIENT;
    SeatsFull { .. } => CHANGE, CLIENT;
    OverCapacity { .. } => CHANGE, CLIENT;
    KeyNotYours { .. } => CHANGE, CLIENT;
    ChartCycle { .. } => CHANGE, CLIENT;
    MergeCarriesGuardedKeys { .. } => CHANGE, CLIENT;
    ThoughtTooLong { .. } => CHANGE, CLIENT;
    MergeOverfillsRoom { .. } => CHANGE, CLIENT;
    MergeThoughtTooLong { .. } => CHANGE, CLIENT;
    RoleFieldGuarded { .. } => CHANGE, CLIENT;
    ChallengeIssued { .. } => CHANGE, CLIENT;
    VoucherIssued { .. } => CHANGE, CLIENT;
    UnknownRight { .. } => CHANGE, CLIENT;
    // A held role frees when its lease ends.
    RoleTaken { .. } => RETRY, CLIENT;
    RoleNotHeld { .. } => CHANGE, CLIENT;
    UnknownEntity { .. } => CHANGE, CLIENT;
    NothingToMerge { .. } => CHANGE, CLIENT;
    DocumentMergedWithAThing { .. } => CHANGE, CLIENT;
    MergeIntoDescendant { .. } => CHANGE, CLIENT;
    AlreadyMerged { .. } => CHANGE, CLIENT;
    NothingToRename { .. } => CHANGE, CLIENT;
    HandleMoved { .. } => CHANGE, CLIENT;
    SuppliedHandle { .. } => CHANGE, CLIENT;
    AlreadyRetracted { .. } => CHANGE, CLIENT;
    AlreadyArchived { .. } => CHANGE, CLIENT;
    NotArchived { .. } => CHANGE, CLIENT;
    NotRetractable { .. } => CHANGE, CLIENT;
    UnsourcedObservation => CHANGE, CLIENT;
    // A claim only the operator can bless.
    UnconfirmedPromotion => PERSON, CLIENT;
    UnstatedProvenance => CHANGE, CLIENT;
    TestimonyRewritten { .. } => CHANGE, CLIENT;
    AppClaimRewritten { .. } => CHANGE, CLIENT;
    KeyInOtherBag { .. } => CHANGE, CLIENT;
    UnreceiptedSettling => CHANGE, CLIENT;
    ReceiptWithoutSettling => CHANGE, CLIENT;
    Store(..) => RETRY, SERVER;
    // Stored damage, which sending the call again or changing it cannot help:
    // only a person repairs it.
    StoredDamage { .. } => PERSON, SERVER;
    // A store that answered and refused: a constraint the caller's input broke,
    // which sending the same call again meets again. Not an outage.
    Refused(..) => CHANGE, SERVER;
    // A collision clears on the next try.
    Conflict => RETRY, SERVER;
    FoldBehind { .. } => LANDED_OR_UNKNOWN, SERVER;
}
