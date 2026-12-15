//! "A booted session reads a skill beside its own bot. What happens to the
//! boot arguments it sent with it?"
//!
//! **A call never has an argument silently ignored.** The skill is served when
//! the call carries the key of a live run of the named bot and nothing else a
//! boot would act on. A role claim beside it refuses the whole call and names
//! `claim`, and the role stays free for a call that boots.
