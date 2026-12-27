//! Stable raw-vector serde for the default semantic store.

use super::*;

impl Serialize for SemanticStore {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeStruct;
        if self.is_unreadable() {
            return Err(serde::ser::Error::custom(crate::unreadable::REFUSAL));
        }
        // A store without a declared build identity keeps the stable two-field layout
        // every earlier image carries (the legacy v2 golden pins it); the identity field
        // is written only once a build declares one (MEDULLA-FEDERATED-QUERY-R040.5.6).
        let declared = self.declared.stored(self.space.as_ref(), self.dim());
        let fields = 2 + usize::from(self.identity.is_some()) + usize::from(declared.is_some());
        let mut state = serializer.serialize_struct("SemanticStore", fields)?;
        state.serialize_field("embeddings", &self.embeddings)?;
        state.serialize_field("space", &self.space)?;
        match &self.identity {
            Some(identity) => state.serialize_field("identity", identity)?,
            None => state.skip_field("identity")?,
        }
        match declared {
            Some(declared) => state.serialize_field("declared", declared)?,
            None => state.skip_field("declared")?,
        }
        state.end()
    }
}

impl<'de> Deserialize<'de> for SemanticStore {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Raw {
            #[serde(default)]
            embeddings: HashMap<String, Vec<f32>>,
            #[serde(default)]
            space: Option<EmbeddingSpaceRef>,
            #[serde(default)]
            identity: Option<IndexIdentity>,
            #[serde(default)]
            declared: Option<crate::declaration::Declared>,
        }
        let raw = Raw::deserialize(deserializer)?;
        if let Some(space) = raw.space.as_ref() {
            space.validate().map_err(serde::de::Error::custom)?;
        }
        validate_persisted_embeddings(&raw.embeddings, raw.space.as_ref())
            .map_err(serde::de::Error::custom)?;
        let width = raw.embeddings.values().next().map_or(0, Vec::len);
        let declared =
            crate::declaration::Declared::restored(raw.declared, raw.space.as_ref(), width)
                .map_err(serde::de::Error::custom)?;
        Ok(Self {
            embeddings: raw.embeddings,
            declared,
            space: raw.space,
            identity: raw.identity,
            index: RwLock::new(HnswIndex::empty()),
            generation: crate::semantic::GenerationStamp::fresh(),
        })
    }
}
