use jojobot_domain::mailbox::MailboxError;

use crate::answer::lane::*;

// **Each mailbox refusal once**: its stable code, the word that says who fixes it, and the
// side a protocol error puts it on. A kind added to the error with no row does not compile.
// `person` is a card nothing can read, a quarantine a session decided, a bot holding two
// boxes and a kind set nothing re-reads; `retry` is a failure the same call may get past.
crate::answer::lane_refusal_codes! {
mailbox_refusal_code, MAILBOXES_REFUSAL_CODES, mailbox_lane, MailboxError;
    Indeterminate => LANDED_OR_UNKNOWN, SERVER;
    InvalidName(..) => CHANGE, CLIENT;
    InvalidMessageId(..) => CHANGE, CLIENT;
    InvalidMessage(..) => CHANGE, CLIENT;
    UnknownMessage { .. } => CHANGE, CLIENT;
    Quarantined { .. } => PERSON, CLIENT;
    QuarantinedOnPurpose { .. } => PERSON, CLIENT;
    NotYourMessage { .. } => CHANGE, CLIENT;
    AlreadyProcessed { .. } => CHANGE, CLIENT;
    AlreadySuperseded { .. } => CHANGE, CLIENT;
    CannotSupersede(..) => CHANGE, CLIENT;
    Store(..) => RETRY, SERVER;
    // A store that answered and refused: a constraint the caller's input broke, which
    // sending the same call again meets again. Not an outage.
    Refused(..) => CHANGE, SERVER;
    Conflict => RETRY, SERVER;
    OwnerHasMultipleBoxes { .. } => PERSON, CLIENT;
    NameTaken { .. } => CHANGE, CLIENT;
    KindsNeverLoaded => PERSON, CLIENT;
}
