use super::*;
use jojobot_domain::log::claims::State;
use jojobot_domain::memory::{kinds, types::DeclaredType, view_inputs};
use jojobot_query_api::{Board, ViewAnswer, ViewOutcome, ViewRequest};

pub(crate) async fn read_view(reads: &Reads, view: &EntityId) -> Result<graph::Asked, MemoryError> {
    let held = reads.fields(view).await?;
    let facts = reads.recall(view).await?;
    Ok(graph::asked_by_view(&held, &facts))
}

pub(crate) fn bind_view(
    asked: graph::Asked,
    view: &EntityId,
    given: &BTreeMap<String, String>,
    state: &State,
    today: jiff::civil::Date,
) -> Result<(graph::Asked, Option<EntityId>), view_inputs::Refusal> {
    asked.filled(view.as_str(), given, state, today)
}

pub(super) async fn prepare(
    reads: &Reads,
    request: ViewRequest,
) -> Result<(Question, ViewAnswer), Failed> {
    let view = request.view;
    let asked = read_view(reads, &view).await.map_err(Failed::Selection)?;
    let named = |error| Failed::Preparation("the things it names", error);
    // The instance owns the frame for every read whose caller states no zone.
    let frame = crate::orientation::instance_zone::unzoned_frame(reads).await;
    let today = request.clock.today_in(&frame);
    let ready = asked.ready;
    let declared = view_inputs::parse(asked.inputs.as_deref().unwrap_or(""));
    let takes = declared.as_deref().unwrap_or_default();
    // Only declared URL fields are inputs; a tracking parameter is not a call argument.
    let given: BTreeMap<_, _> = request
        .inputs
        .into_iter()
        .filter(|(name, value)| takes.iter().any(|d| d.name == *name) && !value.trim().is_empty())
        .collect();
    // The choices and the values bound are read in one State, so they agree.
    let (choices, unasked, filled) = reads
        .at(|state| {
            let unasked = given.is_empty()
                && view_inputs::bind(view.as_str(), takes, &given, state, today).is_err();
            (
                Reads::list_entities_from(state, None),
                unasked,
                bind_view(asked, &view, &given, state, today),
            )
        })
        .map_err(named)?;
    let choices = choices.map_err(named)?;
    let mut meta = ViewAnswer {
        inputs: declared.clone().unwrap_or_default(),
        choices,
        shown: Vec::new(),
        ready,
        outcome: match unasked {
            true => ViewOutcome::NeedsInputs,
            false => ViewOutcome::Answered,
        },
        board: None,
    };
    let question = async {
        let (asked, parent) = filled.map_err(|e| MemoryError::InvalidQuery(e.words))?;
        let set = reads.kind_set().await?;
        let kind = asked
            .selects
            .as_deref()
            .map(|token| set.resolve(token.trim()))
            .transpose()
            .map_err(|why| MemoryError::InvalidQuery(why.to_string()))?;
        if asked.ready.is_some() && kind.is_some_and(|k| k != EntityKind::WORK) {
            return Err(MemoryError::InvalidQuery(
                "it asks what is ready, which only work answers.".into(),
            ));
        }
        let answers_type = match asked.answers_type.as_deref() {
            None => None,
            Some(name) => Some(
                DeclaredType::named(&reads.declared_types().await?, name)
                    .cloned()
                    .ok_or_else(|| {
                        MemoryError::InvalidQuery(format!("no declared type is called '{name}'"))
                    })?,
            ),
        };
        meta.shown = asked.keys.clone().unwrap_or_default();
        let mut question = Question::of_view(&view, &asked, kind, answers_type, parent, today)?;
        // The board annotation belongs to this named view, never to every work query.
        question.view = Some(ViewRequest {
            view: view.clone(),
            inputs: Default::default(),
            clock: request.clock,
        });
        Ok(question)
    }
    .await;
    match question {
        Ok(question) => Ok((question, meta)),
        Err(error) => {
            if matches!(meta.outcome, ViewOutcome::Answered) {
                meta.outcome = match error {
                    error if super::super::declined::is_a_failed_read(&error) => {
                        ViewOutcome::Unreadable("the declared types", error)
                    }
                    MemoryError::ViewNarrowsNothing { view } => {
                        ViewOutcome::Refused(super::narrows_nothing_words(&view))
                    }
                    error => ViewOutcome::Refused(error.to_string()),
                };
            }
            Ok((Question::about(view, None, None), meta))
        }
    }
}

pub(super) fn is_board(question: &Question) -> bool {
    question
        .view
        .as_ref()
        .is_some_and(|v| v.view.as_str() == "view:board")
}

pub(crate) async fn board_of(
    reads: &Reads,
    parent: Option<&EntityId>,
    objects: &[graph::Object],
) -> Result<Board, MemoryError> {
    // An unreadable instance is not an instance that mapped no status words (rule 130).
    let instance = crate::orientation::instance_zone::instance_fields_of(reads).await?;
    let project = match parent {
        Some(id) => Some(reads.fields(id).await?),
        None => None,
    };
    let mut status_words = kinds::accepted_words(&instance, project.as_ref());
    let mut finished = std::collections::BTreeSet::new();
    for object in objects {
        let word = object
            .fields
            .get(kinds::STATUS)
            .cloned()
            .unwrap_or_default();
        if !status_words.contains(&word) {
            status_words.push(word);
        }
        if jojobot_domain::memory::completion::is_met(
            object.entity.kind.as_token(),
            &object.fields,
            &instance,
        ) {
            finished.insert(object.entity.id.clone());
        }
    }
    Ok(Board {
        status_words,
        done: finished.len(),
        finished,
    })
}
