//! **The homepage and the page of a kind**, both listings of what the store
//! holds.
//!
//! The homepage is the root of the filesystem: a box for each kind that has
//! members (how many, the three written last, a link to all of them), the box of
//! what is due, and the top level below them. **jojobot ranks nothing here**: the
//! only order is when a thing was last written, or its handle.
//!
//! A thing's **last write** is the moment jojobot took in the newest claim on
//! it. It is read for every thing in one pass of the store's scan, so a page of
//! many things costs one read and not one for each.

use std::collections::{BTreeMap, HashMap};

use axum::{
    extract::{Path, Query, State},
    response::Response,
};
use jiff::Timestamp;
use jojobot_domain::memory::{Entity, EntityId, MemoryError};

use crate::PageState;
use crate::{org, pages, shell, tree};

/// Where the page of a kind lives: `/ui/kind/<kind>/`. It is no entity's path,
/// so the gate knows the prefix ([`crate::require_browser`]).
pub const KIND_PATH: &str = "/ui/kind/";

/// The most a kind's box shows of its members.
const SHOWN: usize = 3;

/// The viewer's choice of order for a listing: `?sort=name` (the default) or
/// `?sort=written`.
#[derive(Debug, Default, serde::Deserialize)]
pub struct Sort {
    #[serde(default)]
    sort: Option<String>,
}

impl Sort {
    fn by_write(&self) -> bool {
        self.sort.as_deref() == Some("written")
    }
}

/// **What recall counts for every thing that stands**: the newest write of any
/// kind on it (`written_at`) and how much stands under it (`children`). Both come
/// from one counted question, so the page works out neither.
struct Counted {
    written: HashMap<EntityId, Timestamp>,
    inside: HashMap<EntityId, Inside>,
    timings: Vec<String>,
}

/// **One counted question for each selection**, merged: a question with no
/// selection is refused, so a page names the roots and the kinds it lists.
async fn counted(
    queries: &jojobot_query_api::QueryHandle,
    selections: Vec<jojobot_query_api::Selection>,
) -> Result<Counted, MemoryError> {
    let mut counted = Counted {
        written: HashMap::new(),
        inside: HashMap::new(),
        timings: Vec::new(),
    };
    for select in selections {
        let label = format!("{select:?}");
        let started = std::time::Instant::now();
        counted.merge(counted_by(queries, select).await?);
        let timing = format!("INDEXPHASE counted {label}: {:?}", started.elapsed());
        eprintln!("{timing}");
        counted.timings.push(timing);
    }
    Ok(counted)
}

impl Counted {
    fn merge(&mut self, other: Counted) {
        self.written.extend(other.written);
        self.inside.extend(other.inside);
        self.timings.extend(other.timings);
    }
}

async fn counted_by(
    queries: &jojobot_query_api::QueryHandle,
    select: jojobot_query_api::Selection,
) -> Result<Counted, MemoryError> {
    let asked = jojobot_query_api::Question::new(
        select,
        jojobot_query_api::Include {
            facts: false,
            prose: false,
            stood_for: false,
            counted: true,
            status: None,
        },
        None,
        None,
    );
    let answer = queries
        .ask(&jojobot_domain::actor::Actor::Operator, asked)
        .await
        .map_err(|failed| match failed {
            jojobot_query_api::Failed::Selection(error)
            | jojobot_query_api::Failed::Readiness(error)
            | jojobot_query_api::Failed::Preparation(_, error) => error,
        })?;
    let mut counted = Counted {
        written: HashMap::new(),
        inside: HashMap::new(),
        timings: Vec::new(),
    };
    for object in answer.selected.objects {
        if let Some(newest) = object.ages.and_then(|ages| ages.newest) {
            counted.written.insert(object.entity.id.clone(), newest);
        }
        if let Some(children) = object.children {
            counted.inside.insert(
                object.entity.id,
                Inside {
                    direct: children.live,
                    all: children.subtree,
                },
            );
        }
    }
    Ok(counted)
}

/// **The things that stand**: not archived, not folded into another. Every
/// count, box and listing here is made of these and no others.
fn standing(entities: &[Entity]) -> Vec<&Entity> {
    entities.iter().filter(|e| e.browsable()).collect()
}

/// **A moment as the day it fell on in the instance's zone**, the day the rest of
/// the operator's window reads: the frame is read once for a page, and the clock
/// turns each moment into a day in it.
type DayOf<'a> = &'a dyn Fn(Timestamp) -> String;

pub(crate) async fn day_of_in_the_instance_zone(
    state: &PageState,
    queries: &jojobot_query_api::QueryHandle,
) -> impl Fn(Timestamp) -> String + use<> {
    // **The instance's record is asked of the query handle** like any other thing,
    // and the frame is worked out from the fields it holds: UTC when it holds no
    // zone, one this build cannot resolve, or cannot be read.
    let asked = jojobot_query_api::Question::about(
        EntityId(jojobot_domain::memory::INSTANCE_RECORD.to_string()),
        None,
        None,
    );
    let frame = match queries
        .ask(&jojobot_domain::actor::Actor::Operator, asked)
        .await
    {
        Ok(answered) => jojobot_query_api::words::frame_of_fields(
            &answered
                .selected
                .objects
                .into_iter()
                .next()
                .map(|object| object.fields)
                .unwrap_or_default(),
        ),
        Err(_) => jiff::tz::TimeZone::UTC,
    };
    let clock = state.clock;
    move |moment| clock.day_of(moment, &frame).to_string()
}

/// **Things in the order a listing is asked for**: by handle, or the thing
/// written last first with ties in handle order.
fn ordered<'a>(
    mut things: Vec<&'a Entity>,
    written: &HashMap<EntityId, Timestamp>,
    by_write: bool,
) -> Vec<&'a Entity> {
    things.sort_by(|a, b| {
        if by_write {
            written
                .get(&b.id)
                .cmp(&written.get(&a.id))
                .then_with(|| a.id.cmp(&b.id))
        } else {
            a.id.cmp(&b.id)
        }
    });
    things
}

/// **The listing table**: path, kind, how many things sit directly inside, and
/// the day of the last write.
fn listing(
    id: &str,
    things: &[&Entity],
    inside: &HashMap<EntityId, Inside>,
    written: &HashMap<EntityId, Timestamp>,
    by_id: &HashMap<&EntityId, &Entity>,
    day_of: DayOf<'_>,
) -> String {
    let rows: Vec<Vec<(&str, String)>> = things
        .iter()
        .map(|entity| {
            vec![
                (
                    "p",
                    format!(
                        "<a href=\"{}\">{}/</a>",
                        pages::escape(&tree::canonical_path(entity, by_id)),
                        pages::escape(entity.id.as_str())
                    ),
                ),
                ("k", pages::escape(entity.kind.as_token())),
                (
                    "n",
                    inside.get(&entity.id).map_or("—".to_string(), Inside::cell),
                ),
                (
                    "d",
                    written
                        .get(&entity.id)
                        .map_or("—".to_string(), |m| day_of(*m)),
                ),
            ]
        })
        .collect();
    shell::row_table(id, "fs", &["path", "kind", "inside", "last write"], &rows)
}

/// **How much stands under a thing**: the things directly inside it, and every
/// thing in its whole subtree. `recall` counts only the first, so a row says both
/// when they differ and never makes a deep branch look shallow.
#[derive(Debug, Default, Clone, Copy)]
struct Inside {
    direct: usize,
    all: usize,
}

impl Inside {
    /// One number when the subtree is no deeper than the first level.
    fn cell(&self) -> String {
        if self.all > self.direct {
            format!(
                "{}<span class=\"m\"> · {} in all</span>",
                self.direct, self.all
            )
        } else {
            self.direct.to_string()
        }
    }
}

/// The sort links for a listing's heading.
fn sort_links(path: &str) -> String {
    format!(
        "<a href=\"{path}?sort=name\">sort by name</a> · <a href=\"{path}?sort=written\">by last write</a>"
    )
}

/// **One kind's box**: its name, how many stand, the three written last and the
/// way to all of them.
fn kind_box(
    kind: &str,
    members: &[&Entity],
    written: &HashMap<EntityId, Timestamp>,
    by_id: &HashMap<&EntityId, &Entity>,
    day_of: DayOf<'_>,
) -> String {
    let newest = ordered(members.to_vec(), written, true);
    let mut list = String::from("<ul>\n");
    for entity in newest.iter().take(SHOWN) {
        list.push_str(&format!(
            "<li><span class=\"t\"><a href=\"{}\">{}</a></span><span class=\"m\">{}</span></li>\n",
            pages::escape(&tree::canonical_path(entity, by_id)),
            pages::escape(&entity.name),
            written
                .get(&entity.id)
                .map_or(String::new(), |m| day_of(*m)),
        ));
    }
    list.push_str("</ul>\n");
    let mut foot = format!(
        "<a href=\"{KIND_PATH}{}/\">all {}</a>",
        pages::escape(kind),
        members.len()
    );
    // The org chart is the bots' own way in.
    if kind == "bot" {
        foot.push_str(&format!(" · <a href=\"{}\">org chart</a>", org::PATH));
    }
    shell::boxed_as(
        &format!("kind-{kind}"),
        false,
        &pages::escape(kind),
        &members.len().to_string(),
        &format!("{list}<div class=\"foot\">{foot}</div>"),
    )
}

/// **The box of what is due**, from the due view run as its page runs it. A view
/// that cannot be run puts its words in the box instead.
async fn due_box(
    state: &PageState,
    queries: &jojobot_query_api::QueryHandle,
    by_id: &HashMap<&EntityId, &Entity>,
) -> String {
    match pages::answer_named_view(state, queries, "view:due").await {
        Err(why) => shell::boxed_as("due", true, "due", "", &why),
        Ok(answer) => {
            let mut list = String::from("<ul>\n");
            for object in &answer.found {
                list.push_str(&format!(
                    "<li><span class=\"t\"><a href=\"{}\">{}</a></span></li>\n",
                    pages::escape(&tree::canonical_path(&object.entity, by_id)),
                    pages::escape(&object.entity.name),
                ));
            }
            list.push_str("</ul>\n");
            shell::boxed_as(
                "due",
                true,
                "due",
                &answer.found.len().to_string(),
                &if answer.found.is_empty() {
                    "<p>Nothing is due.</p>".to_string()
                } else {
                    list
                },
            )
        }
    }
}

/// **Everything the homepage lists**: the roots, the kind boxes and the due box,
/// or the page that says the store could not be read.
pub async fn body(
    state: &PageState,
    queries: &jojobot_query_api::QueryHandle,
    entities: &[Entity],
    sort: &Sort,
) -> Result<String, MemoryError> {
    let by_id: HashMap<&EntityId, &Entity> = entities.iter().map(|e| (&e.id, e)).collect();
    let standing = standing(entities);

    let day_of = day_of_in_the_instance_zone(state, queries).await;
    let mut kinds: BTreeMap<&str, Vec<&Entity>> = BTreeMap::new();
    for entity in &standing {
        kinds
            .entry(entity.kind.as_token())
            .or_default()
            .push(entity);
    }
    let mut asked = vec![jojobot_query_api::Selection {
        roots: true,
        ..Default::default()
    }];
    asked.extend(kinds.values().map(|members| jojobot_query_api::Selection {
        kind: Some(members[0].kind),
        ..Default::default()
    }));
    let Counted {
        written,
        inside,
        mut timings,
    } = counted(queries, asked).await?;
    let started = std::time::Instant::now();
    let mut boxes: Vec<String> = kinds
        .iter()
        .map(|(kind, members)| kind_box(kind, members, &written, &by_id, &day_of))
        .collect();
    timings.push(format!(
        "INDEXPHASE html kind boxes: {:?}",
        started.elapsed()
    ));
    let started = std::time::Instant::now();
    boxes.push(due_box(state, queries, &by_id).await);
    timings.push(format!("INDEXPHASE due: {:?}", started.elapsed()));
    let started = std::time::Instant::now();

    let roots: Vec<&Entity> = standing
        .iter()
        .copied()
        .filter(|e| e.parent.is_none())
        .collect();
    let roots = ordered(roots, &written, sort.by_write());
    let note = format!("top level · {} things · {}", roots.len(), sort_links("/"));
    let table = listing("roots", &roots, &inside, &written, &by_id, &day_of);
    let content = format!(
        "{}\n{}",
        shell::grid(&boxes),
        shell::boxed_as("top", false, "/", &note, &table)
    );
    timings.push(format!("INDEXPHASE html roots: {:?}", started.elapsed()));
    for timing in &timings {
        eprintln!("{timing}");
    }
    Ok(format!("{content}\n<!--\n{}\n-->", timings.join("\n")))
}

/// `/ui/kind/<kind>/` — every thing of one kind that stands, in the shell. A kind
/// nothing holds has no page.
pub(crate) async fn kind_page(
    State(state): State<PageState>,
    Path(kind): Path<String>,
    Query(sort): Query<Sort>,
) -> Response {
    let queries = state.queries.clone();
    let entities = match queries
        .entity_index(&jojobot_domain::actor::Actor::Operator)
        .await
    {
        Ok(entities) => entities,
        Err(err) => return pages::unreadable(err),
    };
    let by_id: HashMap<&EntityId, &Entity> = entities.iter().map(|e| (&e.id, e)).collect();
    let standing = standing(&entities);
    let members: Vec<&Entity> = standing
        .iter()
        .copied()
        .filter(|e| e.kind.as_token() == kind)
        .collect();
    if members.is_empty() {
        return pages::not_found();
    }
    let Counted {
        written, inside, ..
    } = match counted(
        &queries,
        vec![jojobot_query_api::Selection {
            kind: Some(members[0].kind),
            ..Default::default()
        }],
    )
    .await
    {
        Ok(counted) => counted,
        Err(err) => return pages::unreadable(err),
    };
    let day_of = day_of_in_the_instance_zone(&state, &queries).await;
    let here = format!("{KIND_PATH}{}/", pages::escape(&kind));
    let members = ordered(members, &written, sort.by_write());
    let note = format!("{} things · {}", members.len(), sort_links(&here));
    let table = listing("things", &members, &inside, &written, &by_id, &day_of);
    pages::html(&shell::page(
        &format!("Every {kind}"),
        "",
        &shell::boxed_as("kind", false, &pages::escape(&kind), &note, &table),
    ))
}
