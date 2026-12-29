//! **The measures of a write that no job was handed to.**

use std::sync::Arc;

use super::State;
use super::job::CaptureJob;
use crate::actor::Actor;
use crate::memory::{self, EntityId, NewFact};

/// **The actor of a write that names no bot**: a capture with no job and no writer bot
/// is decided under it, and a run that belongs to a bot then names the bot.
pub const BOTLESS_ACTOR: &str = "jojobot";

/// **The job a call that carries none is decided under**: the actor named, no claim
/// weighed and no boot measured, as the store's writes without a job always were.
pub fn jobless_job(actor: &Actor) -> CaptureJob {
    let size = Arc::new(|_: &State, _: &EntityId, _: Option<&memory::Fact>| {
        Some(super::ClaimSize {
            size: 0,
            room: usize::MAX,
            row: None,
        })
    });
    CaptureJob {
        actor: actor.clone(),
        size,
        boot: None,
    }
}

/// **The actor of a claim written with no job**: the app that stamped it, else the
/// bot the claim names as its writer, else the engine.
pub fn jobless_actor(fact: &NewFact) -> Actor {
    let app = fact
        .app_stamp
        .as_ref()
        .and_then(|stamp| crate::app::AppId::parse(&stamp.app).ok());
    match (&fact.written_by_bot, app) {
        (_, Some(app)) => Actor::App(app),
        (Some(bot), None) => Actor::Bot(bot.clone()),
        (None, None) => Actor::System(BOTLESS_ACTOR.into()),
    }
}
