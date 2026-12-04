use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::api::Id;

#[derive(Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Draft {
    pub revision: u64,
    pub set_id: String,
    #[serde(skip_serializing)]
    pub name: String,
    pub track_ids: Vec<Id>,
    pub notes: String,
    pub seed_track_id: Option<Id>,
    #[serde(default)]
    pub transitions: BTreeMap<String, Transition>,
    #[serde(default)]
    pub track_notes: BTreeMap<Id, String>,
}

impl Draft {
    pub fn seed(&self) -> Option<Id> {
        self.seed_track_id
            .filter(|id| self.track_ids.contains(id))
            .or_else(|| self.track_ids.last().copied())
    }
}

#[derive(Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Transition {
    pub notes: String,
    pub practiced: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rehearsal: Option<Rehearsal>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mix_out: Option<MixPoint>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mix_in: Option<MixPoint>,
    #[serde(flatten)]
    pub plan: BTreeMap<String, Value>,
}

#[derive(Clone, Copy, Default, Deserialize, Serialize, PartialEq)]
#[serde(rename_all = "kebab-case")]
pub(super) enum Rehearsal {
    #[default]
    NotTried,
    NeedsWork,
    Works,
}

impl Rehearsal {
    pub const ALL: [Self; 3] = [Self::NotTried, Self::NeedsWork, Self::Works];

    pub fn label(self) -> &'static str {
        match self {
            Self::NotTried => "Not tried",
            Self::NeedsWork => "Needs work",
            Self::Works => "Works on decks",
        }
    }
}

impl Transition {
    pub fn rehearsal(&self) -> Rehearsal {
        self.rehearsal.unwrap_or(if self.practiced {
            Rehearsal::Works
        } else {
            Rehearsal::NotTried
        })
    }
}

#[derive(Clone, Deserialize, Serialize)]
pub(super) struct MixPoint {
    pub time: f64,
    pub label: String,
    pub kind: MixPointKind,
}

#[derive(Clone, Copy, Deserialize, Serialize, PartialEq)]
#[serde(rename_all = "lowercase")]
pub(super) enum MixPointKind {
    Cue,
    Phrase,
}

#[derive(Deserialize)]
pub(super) struct Analysis {
    duration: Option<f64>,
    #[serde(default)]
    anchors: Vec<MixPoint>,
}

impl Analysis {
    pub fn choices(mut self, incoming: bool) -> Vec<MixPoint> {
        let Some(duration) = self.duration.filter(|d| d.is_finite() && *d > 0.0) else {
            return Vec::new();
        };
        self.anchors.retain(|a| {
            (0.0..duration).contains(&a.time)
                && if incoming {
                    a.time <= duration / 3.0
                } else {
                    a.time >= duration * 2.0 / 3.0
                }
        });
        let preferred = if incoming { "intro" } else { "outro" };
        let priority = |a: &MixPoint| {
            if a.kind == MixPointKind::Cue {
                0
            } else if a
                .label
                .split(|ch: char| !ch.is_alphanumeric() && ch != '_')
                .next()
                .is_some_and(|word| word.eq_ignore_ascii_case(preferred))
            {
                1
            } else {
                2
            }
        };
        self.anchors.sort_by(|a, b| {
            priority(a).cmp(&priority(b)).then_with(|| {
                if incoming {
                    a.time.total_cmp(&b.time)
                } else {
                    b.time.total_cmp(&a.time)
                }
            })
        });
        let mut chosen: Vec<MixPoint> = Vec::new();
        for anchor in self.anchors {
            if chosen.iter().all(|a| (a.time - anchor.time).abs() >= 1.0) {
                chosen.push(anchor);
                if chosen.len() == 3 {
                    break;
                }
            }
        }
        chosen.sort_by(|a, b| a.time.total_cmp(&b.time));
        chosen
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Summary {
    pub id: String,
    pub name: String,
    pub track_count: usize,
}

#[derive(Deserialize)]
pub(super) struct Sets {
    pub sets: Vec<Summary>,
}

#[derive(Deserialize)]
pub(super) struct OpenedSet {
    pub draft: Draft,
    pub sets: Option<Vec<Summary>>,
}

#[derive(Deserialize)]
pub(super) struct RenamedSet {
    pub set: Summary,
}

#[derive(Deserialize)]
pub(super) struct Gaps {
    pub gaps: Vec<Gap>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Gap {
    pub kind: String,
    pub track_id: Id,
    pub title: String,
    pub missing: Vec<String>,
}

#[derive(Deserialize)]
pub(super) struct Suggestions {
    pub candidates: Vec<Candidate>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Candidate {
    pub track_id: Id,
    pub title: String,
    pub artist: Option<String>,
    pub bpm: Option<f64>,
    pub key: Option<String>,
}

#[derive(Deserialize)]
pub(super) struct AiStatus {
    pub configured: bool,
    pub source: Option<String>,
}

#[derive(Deserialize)]
pub(super) struct Insights {
    pub suggestions: Vec<Insight>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Insight {
    pub candidate_id: String,
    pub reason: String,
}
