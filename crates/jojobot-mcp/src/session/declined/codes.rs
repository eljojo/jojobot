use jojobot_domain::session::SessionError;

use crate::answer::lane::*;

// **Each session refusal once**: its stable code, the word that says who fixes it, and the
// side a protocol error puts it on. A kind added to the error with no row does not compile.
crate::answer::lane_refusal_codes! {
session_refusal_code, SESSION_REFUSAL_CODES, session_lane, SessionError;
    Indeterminate => LANDED_OR_UNKNOWN, SERVER;
    InvalidId(..) => CHANGE, CLIENT;
    InvalidEntry(..) => CHANGE, CLIENT;
    UnknownSession { .. } => CHANGE, CLIENT;
    Closed { .. } => CHANGE, CLIENT;
    NotWrapped { .. } => CHANGE, CLIENT;
    NoEntries { .. } => CHANGE, CLIENT;
    NotABeat { .. } => CHANGE, CLIENT;
    Store(..) => RETRY, SERVER;
    // Stored data that does not read is damage the same call meets again, so it is a
    // person's, whichever field holds it.
    Unreadable { .. } => PERSON, SERVER;
    // A store that answered and refused: a constraint the caller's input broke, which
    // sending the same call again meets again. Not an outage.
    Refused(..) => CHANGE, SERVER;
    Conflict => RETRY, SERVER;
    KindsNeverLoaded => PERSON, CLIENT;
}
