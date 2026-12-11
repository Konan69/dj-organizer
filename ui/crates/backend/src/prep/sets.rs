use crate::model::TrackId;
use crate::store::Store;
use anyhow::{Result, anyhow, ensure};
use icu_collator::Collator;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::time::{SystemTime, UNIX_EPOCH};
use uuid::Uuid;

use crate::prep::Transition;

const SETS_KEY: &str = "prep_sets_v1";

#[derive(Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Draft {
    #[serde(skip)]
    pub set_id: String,
    #[serde(skip)]
    pub name: String,
    pub revision: u64,
    pub track_ids: Vec<TrackId>,
    pub notes: String,
    pub seed_track_id: Option<TrackId>,
    pub transitions: BTreeMap<String, Transition>,
    pub track_notes: BTreeMap<TrackId, String>,
    pub sequences: Vec<Sequence>,
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Sequence {
    pub track_ids: Vec<TrackId>,
    pub name: String,
    pub notes: String,
}

impl Draft {
    pub fn seed(&self) -> Option<TrackId> {
        self.seed_track_id
            .filter(|id| self.track_ids.contains(id))
            .or_else(|| self.track_ids.last().copied())
    }
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct SavedSet {
    id: String,
    name: String,
    updated_at: u64,
    draft: Draft,
}

impl SavedSet {
    fn new(name: String, draft: Draft) -> Self {
        Self {
            id: format!("set-{}", Uuid::new_v4()),
            name,
            updated_at: now(),
            draft,
        }
    }

    fn draft(&self) -> Draft {
        Draft {
            set_id: self.id.clone(),
            name: self.name.clone(),
            ..self.draft.clone()
        }
    }

    fn summary(&self) -> SetSummary {
        SetSummary {
            id: self.id.clone(),
            name: self.name.clone(),
            track_count: self.draft.track_ids.len(),
            updated_at: self.updated_at,
        }
    }
}

#[derive(PartialEq, Eq)]
pub struct SetSummary {
    pub id: String,
    pub name: String,
    pub track_count: usize,
    pub updated_at: u64,
}

pub struct OpenedSet {
    pub draft: Draft,
    pub sets: Option<Vec<SetSummary>>,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Registry {
    version: u8,
    active_set_id: String,
    sets: Vec<SavedSet>,
}

impl Registry {
    pub fn load(store: &Store) -> Result<Self> {
        if let Some(raw) = store.meta_get(SETS_KEY)?
            && let Ok(saved) = serde_json::from_str::<Self>(&raw)
            && saved.version == 1
            && saved.sets.iter().any(|set| set.id == saved.active_set_id)
        {
            return Ok(saved);
        }
        let first = SavedSet::new("My first set".to_owned(), Draft::default());
        let registry = Self {
            version: 1,
            active_set_id: first.id.clone(),
            sets: vec![first],
        };
        registry.write(store)?;
        Ok(registry)
    }

    fn write(&self, store: &Store) -> Result<()> {
        store.meta_set(SETS_KEY, &serde_json::to_string(self)?)
    }

    fn index(&self, id: &str) -> Result<usize> {
        self.sets
            .iter()
            .position(|set| set.id == id)
            .ok_or_else(|| anyhow!("Set not found."))
    }

    pub fn draft(&self, id: Option<&str>) -> Result<Draft> {
        Ok(self.sets[self.index(id.unwrap_or(&self.active_set_id))?].draft())
    }

    pub fn list(&self) -> Vec<SetSummary> {
        let collator = Collator::try_new(Default::default(), Default::default())
            .expect("compiled collation data");
        let mut sets: Vec<_> = self.sets.iter().map(SavedSet::summary).collect();
        sets.sort_by(|a, b| {
            b.updated_at
                .cmp(&a.updated_at)
                .then_with(|| collator.compare(&a.name, &b.name))
        });
        sets
    }

    pub fn save(&mut self, store: &Store, mut draft: Draft) -> Result<Draft> {
        let index = self.index(&draft.set_id)?;
        let target = &mut self.sets[index];
        ensure!(
            draft.revision == target.draft.revision,
            "This set changed in another tab. Reload before saving."
        );
        ensure!(
            draft.track_ids.len() <= 500,
            "A set can contain at most 500 tracks."
        );
        ensure!(
            draft.notes.encode_utf16().count() <= 20_000,
            "Set notes are too long."
        );
        for &id in draft.track_ids.iter().chain(draft.seed_track_id.iter()) {
            ensure!(
                store.track(id)?.is_some(),
                "A selected track no longer exists. Reload your library."
            );
        }
        draft.revision += 1;
        target.draft = draft;
        target.updated_at = now();
        self.write(store)?;
        Ok(self.sets[index].draft())
    }

    fn source(&self, (id, revision): (&str, u64)) -> Result<&Draft> {
        let draft = &self.sets[self.index(id)?].draft;
        ensure!(
            draft.revision == revision,
            "This set changed in another tab. Reload before switching."
        );
        Ok(draft)
    }

    pub fn create(
        &mut self,
        store: &Store,
        name: &str,
        from_current: bool,
        source: (&str, u64),
    ) -> Result<OpenedSet> {
        let source = self.source(source)?;
        let draft = if from_current {
            Draft {
                revision: 0,
                ..source.clone()
            }
        } else {
            Draft::default()
        };
        let set = SavedSet::new(clean_name(name)?, draft);
        let draft = set.draft();
        self.active_set_id.clone_from(&set.id);
        self.sets.push(set);
        self.write(store)?;
        Ok(OpenedSet {
            draft,
            sets: Some(self.list()),
        })
    }

    pub fn open(&mut self, store: &Store, id: &str, source: (&str, u64)) -> Result<OpenedSet> {
        self.source(source)?;
        let draft = self.draft(Some(id))?;
        self.active_set_id = id.into();
        self.write(store)?;
        Ok(OpenedSet { draft, sets: None })
    }

    pub fn rename(&mut self, store: &Store, id: &str, name: &str) -> Result<SetSummary> {
        let index = self.index(id)?;
        self.sets[index].name = clean_name(name)?;
        self.sets[index].updated_at = now();
        self.write(store)?;
        Ok(self.sets[index].summary())
    }

    pub fn delete(&mut self, store: &Store, id: &str) -> Result<OpenedSet> {
        ensure!(self.sets.len() > 1, "Keep at least one saved set.");
        let index = self.index(id)?;
        if self.sets.remove(index).id == self.active_set_id {
            self.active_set_id.clone_from(&self.sets[0].id);
        }
        self.write(store)?;
        Ok(OpenedSet {
            draft: self.draft(None)?,
            sets: Some(self.list()),
        })
    }
}

fn clean_name(name: &str) -> Result<String> {
    let name = name.trim();
    ensure!(!name.is_empty(), "Set name cannot be empty.");
    ensure!(name.encode_utf16().count() <= 120, "Set name is too long.");
    Ok(name.to_owned())
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

#[test]
fn notes_follow_the_original_tracks_when_the_set_is_reordered() -> Result<()> {
    let backend = crate::Backend::open_in_memory()?;
    let a = backend.register_audio_file("A.wav".as_ref())?;
    let b = backend.register_audio_file("B.wav".as_ref())?;
    let mut draft = backend.draft(None)?;
    draft.track_ids = vec![a, b];
    draft.track_notes.insert(a, "Loop the vocal".into());
    draft.sequences.push(Sequence {
        track_ids: draft.track_ids.clone(),
        name: "Opening".into(),
        notes: "Swap bass on the one".into(),
    });
    let mut saved = backend.save_draft(draft)?;
    saved.track_ids.reverse();
    backend.save_draft(saved)?;
    let loaded = backend.draft(None)?;
    assert_eq!(loaded.track_notes[&a], "Loop the vocal");
    assert_eq!(loaded.sequences[0].track_ids, [a, b]);
    assert_eq!(loaded.sequences[0].notes, "Swap bass on the one");
    Ok(())
}
