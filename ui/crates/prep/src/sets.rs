use anyhow::{Result, anyhow, ensure};
use dj_core::model::TrackId;
use dj_store::Store;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::time::{SystemTime, UNIX_EPOCH};
use uuid::Uuid;

const SETS_KEY: &str = "prep_sets_v1";
const LEGACY_KEY: &str = "prep_draft_v1";

#[derive(Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Draft {
    pub revision: u64,
    pub track_ids: Vec<TrackId>,
    pub notes: String,
    pub seed_track_id: Option<TrackId>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub transitions: Option<BTreeMap<String, Value>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub track_notes: Option<BTreeMap<String, String>>,
}

impl Draft {
    fn empty() -> Self {
        Self {
            transitions: Some(BTreeMap::new()),
            track_notes: Some(BTreeMap::new()),
            ..Self::default()
        }
    }

    fn full(mut self) -> Self {
        self.transitions.get_or_insert_default();
        self.track_notes.get_or_insert_default();
        self
    }
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SavedSet {
    id: String,
    pub name: String,
    updated_at: u64,
    pub draft: Draft,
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

    pub fn document(&self, full: bool) -> Value {
        let mut doc = if full {
            json!(self.draft.clone().full())
        } else {
            json!(self.draft)
        };
        doc["setId"] = json!(self.id);
        doc["name"] = json!(self.name);
        doc
    }

    fn summary(&self) -> Value {
        json!({"id": self.id, "name": self.name, "trackCount": self.draft.track_ids.len(),
            "updatedAt": self.updated_at})
    }
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Registry {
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

        let draft = store
            .meta_get(LEGACY_KEY)?
            .and_then(|raw| serde_json::from_str::<Value>(&raw).ok())
            .and_then(|raw| {
                let mut draft = json!(Draft::empty());
                draft.as_object_mut()?.extend(raw.as_object()?.clone());
                serde_json::from_value(draft).ok()
            })
            .unwrap_or_else(Draft::empty);
        let first = SavedSet::new("My first set".to_owned(), draft);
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

    fn index(&self, id: Option<&str>) -> Result<usize> {
        let id = id
            .filter(|id| !id.is_empty())
            .unwrap_or(&self.active_set_id);
        self.sets
            .iter()
            .position(|set| set.id == id)
            .ok_or_else(|| anyhow!("Set not found."))
    }

    pub fn get(&self, id: Option<&str>) -> Result<&SavedSet> {
        Ok(&self.sets[self.index(id)?])
    }

    pub fn get_named(&self, name: &str) -> Result<&SavedSet> {
        if name.is_empty() {
            return self.get(None);
        }
        self.get(Some(name)).or_else(|_| {
            self.sets
                .iter()
                .find(|set| set.name == name)
                .ok_or_else(|| anyhow!("Set not found."))
        })
    }

    pub fn list(&self) -> Value {
        let mut sorted: Vec<_> = self.sets.iter().collect();
        sorted.sort_by(|a, b| {
            b.updated_at
                .cmp(&a.updated_at)
                .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
        });
        let sets: Vec<_> = sorted.into_iter().map(SavedSet::summary).collect();
        json!({"sets": sets, "activeSetId": self.active_set_id})
    }

    pub fn save(&mut self, store: &Store, name: &str, doc: Value) -> Result<Value> {
        let target = match doc.get("setId").and_then(Value::as_str) {
            Some(id) => self.get(Some(id))?,
            None => self.get_named(name)?,
        };
        let mut draft: Draft = serde_json::from_value(doc)?;
        if draft.revision != target.draft.revision {
            return Ok(conflict(target, "saving"));
        }
        for &id in draft.track_ids.iter().chain(draft.seed_track_id.iter()) {
            ensure!(
                store.track(id)?.is_some(),
                "A selected track no longer exists. Reload your library."
            );
        }

        let index = self.index(Some(&target.id))?;
        draft.revision += 1;
        self.sets[index].draft = draft;
        self.sets[index].updated_at = now();
        self.write(store)?;
        Ok(self.sets[index].document(false))
    }

    pub fn create(
        &mut self,
        store: &Store,
        name: &str,
        from_current: bool,
        set_id: Option<&str>,
        revision: Option<u64>,
    ) -> Result<Value> {
        let source = self.get(set_id)?;
        if revision.is_some_and(|revision| revision != source.draft.revision) {
            return Ok(conflict(source, "switching"));
        }
        let draft = if from_current {
            Draft {
                revision: 0,
                ..source.draft.clone()
            }
        } else {
            Draft::empty()
        };
        let set = SavedSet::new(clean_name(name)?, draft);
        let doc = set.document(true);
        self.active_set_id.clone_from(&set.id);
        self.sets.push(set);
        self.write(store)?;
        let mut result = self.list();
        result["draft"] = doc;
        Ok(result)
    }

    pub fn open(
        &mut self,
        store: &Store,
        id: &str,
        set_id: Option<&str>,
        revision: Option<u64>,
    ) -> Result<Value> {
        if let Some(revision) = revision {
            let source = self.get(set_id)?;
            if revision != source.draft.revision {
                return Ok(conflict(source, "switching"));
            }
        }
        let target = self.get(Some(id))?;
        let doc = target.document(true);
        self.active_set_id = target.id.clone();
        self.write(store)?;
        Ok(json!({"draft": doc, "activeSetId": self.active_set_id}))
    }

    pub fn rename(&mut self, store: &Store, id: &str, name: &str) -> Result<Value> {
        let index = self.index(Some(id))?;
        self.sets[index].name = clean_name(name)?;
        self.sets[index].updated_at = now();
        self.write(store)?;
        Ok(json!({"set": self.sets[index].summary(), "activeSetId": self.active_set_id}))
    }

    pub fn delete(&mut self, store: &Store, id: &str) -> Result<Value> {
        ensure!(self.sets.len() > 1, "Keep at least one saved set.");
        let index = self.index(Some(id))?;
        if self.sets.remove(index).id == self.active_set_id {
            self.active_set_id.clone_from(&self.sets[0].id);
        }
        self.write(store)?;
        let mut result = self.list();
        result["draft"] = self.get(None)?.document(false);
        Ok(result)
    }
}

fn conflict(set: &SavedSet, operation: &str) -> Value {
    json!({
        "error": format!("This set changed in another tab. Reload before {operation}."),
        "draft": set.document(false),
    })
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
