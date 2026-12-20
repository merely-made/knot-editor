pub use crate::{CollectionOrganization, OrganizeComposition};
use crate::{CollectionError, CollectionItem, DocumentAnchor};
use knot_capture::{KnotRetainError, KnotRetainTargetV1};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

mod placement;

pub const VALIDATION_CARD: sceno::Size2 = sceno::Size2 { w: 164.0, h: 68.0 };

pub fn validation_compiler() -> &'static scenomise::projection::ProjectionCompiler {
    static COMPILER: std::sync::OnceLock<scenomise::projection::ProjectionCompiler> =
        std::sync::OnceLock::new();
    COMPILER.get_or_init(|| {
        scenomise::projection::ProjectionCompiler::new(scenomise::projection::ItemSizes {
            card: VALIDATION_CARD,
        })
    })
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProjectionRecipeMaterial {
    pub snapshot: scenograph::relationship::RelationshipSnapshot,
    pub dataset: scenomise::projection::RelationshipDataset,
    pub anchors: Vec<RecipeSourceAnchor>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub presentation: Option<RecipeScenePresentation>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RecipeScenePresentation {
    pub version: u16,
    pub overview_visible: bool,
    pub background_visible: bool,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub hidden_background_categories: BTreeSet<String>,
    pub foreground_occurrences: BTreeSet<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub motion_roles: BTreeMap<String, seiche::Role>,
    pub pan_x: f32,
    pub pan_y: f32,
    pub zoom: f32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub placement_trace: Option<scenotime::SceneTrace>,
}

impl Default for RecipeScenePresentation {
    fn default() -> Self {
        Self {
            version: 1,
            overview_visible: false,
            background_visible: true,
            hidden_background_categories: BTreeSet::new(),
            foreground_occurrences: BTreeSet::new(),
            motion_roles: BTreeMap::new(),
            pan_x: 0.0,
            pan_y: 0.0,
            zoom: 1.0,
            placement_trace: None,
        }
    }
}

impl RecipeScenePresentation {
    pub fn refresh_version(&mut self) {
        self.version = if !self.motion_roles.is_empty() {
            4
        } else if self.placement_trace.is_some() {
            3
        } else if !self.hidden_background_categories.is_empty() {
            2
        } else {
            1
        };
    }

    fn validate(
        &self,
        dataset: &scenomise::projection::RelationshipDataset,
    ) -> Result<(), CollectionError> {
        if !matches!(self.version, 1 | 2 | 3 | 4)
            || (self.version == 1 && !self.hidden_background_categories.is_empty())
            || (self.version < 3 && self.placement_trace.is_some())
            || (self.version == 3 && self.placement_trace.is_none())
            || (self.version < 4 && !self.motion_roles.is_empty())
            || (self.version == 4 && self.motion_roles.is_empty())
        {
            return Err(CollectionError::Invalid(
                "unsupported recipe scene presentation version".into(),
            ));
        }
        if self.hidden_background_categories.len() > 256 {
            return Err(CollectionError::Invalid(
                "too many recipe scene background categories".into(),
            ));
        }
        if self.hidden_background_categories.iter().any(|category| {
            category.is_empty()
                || !dataset
                    .relationships
                    .iter()
                    .any(|relationship| relationship.kind.as_str() == category.as_str())
        }) {
            return Err(CollectionError::Invalid(
                "recipe scene background category is invalid or undisclosed".into(),
            ));
        }
        if self.foreground_occurrences.len() > 256
            || self.foreground_occurrences.iter().any(|occurrence_id| {
                occurrence_id.is_empty()
                    || !dataset
                        .dataset
                        .occurrences
                        .iter()
                        .any(|occurrence| occurrence.occurrence_id == *occurrence_id)
            })
        {
            return Err(CollectionError::Invalid(
                "recipe scene foreground occurrence is invalid or undisclosed".into(),
            ));
        }
        if self.motion_roles.len() > 256
            || self.motion_roles.keys().any(|occurrence_id| {
                occurrence_id.is_empty()
                    || !dataset
                        .dataset
                        .occurrences
                        .iter()
                        .any(|occurrence| occurrence.occurrence_id == *occurrence_id)
            })
        {
            return Err(CollectionError::Invalid(
                "recipe scene motion role occurrence is invalid or undisclosed".into(),
            ));
        }
        if !self.pan_x.is_finite()
            || !self.pan_y.is_finite()
            || !(-4.0..=4.0).contains(&self.pan_x)
            || !(-4.0..=4.0).contains(&self.pan_y)
        {
            return Err(CollectionError::Invalid(
                "recipe scene pan must be finite and within normalized bounds".into(),
            ));
        }
        if !self.zoom.is_finite() || !(0.25..=4.0).contains(&self.zoom) {
            return Err(CollectionError::Invalid(
                "recipe scene zoom must be finite and within bounds".into(),
            ));
        }
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RecipeSourceAnchor {
    pub node_id: String,
    pub source: DocumentAnchor,
}

impl ProjectionRecipeMaterial {
    pub fn validate(&self) -> Result<(), CollectionError> {
        if self.anchors.len() > 1024 {
            return Err(CollectionError::Invalid(
                "too many recipe source anchors".into(),
            ));
        }
        let bytes = serde_json::to_vec(self)
            .map_err(|error| CollectionError::Invalid(error.to_string()))?;
        if bytes.len() > crate::MAX_TEXT_BYTES {
            return Err(CollectionError::Invalid(
                "projection recipe material exceeds one MiB".into(),
            ));
        }
        validation_compiler()
            .compile_relationship_snapshot(&self.snapshot, &self.dataset)
            .map_err(|issues| {
                CollectionError::Invalid(format!("invalid projection recipe: {issues:?}"))
            })?;
        if let Some(presentation) = &self.presentation {
            presentation.validate(&self.dataset)?;
            if let Some(trace) = &presentation.placement_trace {
                placement::validate(self, trace)?;
            }
        }
        let mut seen = std::collections::HashSet::new();
        for anchor in &self.anchors {
            if !seen.insert(&anchor.node_id)
                || !self
                    .dataset
                    .dataset
                    .occurrences
                    .iter()
                    .any(|occurrence| occurrence.occurrence_id == anchor.node_id)
            {
                return Err(CollectionError::Invalid(
                    "recipe source anchor is duplicate or not disclosed".into(),
                ));
            }
            anchor
                .source
                .validate_shape()
                .map_err(CollectionError::Anchor)?;
            if anchor.source.source_hash.is_none() {
                return Err(CollectionError::Invalid(
                    "recipe source anchor requires a full source hash".into(),
                ));
            }
        }
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CompositionReceipt {
    pub target: KnotRetainTargetV1,
    pub item_id: String,
    pub operation: [u8; 32],
    pub already_retained: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct RetainedCompositionItem {
    pub item: CollectionItem,
    pub author: [u8; 32],
    pub receipt: CompositionReceipt,
    pub organization: CollectionOrganization,
    pub organization_revision: [u8; 32],
}

impl RetainedCompositionItem {
    pub fn from_retention(
        item: CollectionItem,
        author: [u8; 32],
        receipt: CompositionReceipt,
    ) -> Self {
        Self {
            organization: CollectionOrganization::from_item(&item),
            organization_revision: receipt.operation,
            item,
            author,
            receipt,
        }
    }
}

pub trait CompositionRetainPort: Send + Sync {
    fn target(&self) -> &KnotRetainTargetV1;
    fn retain(
        &self,
        expected_target: &KnotRetainTargetV1,
        item: CollectionItem,
    ) -> Result<CompositionReceipt, KnotRetainError>;
    fn list(
        &self,
        expected_target: &KnotRetainTargetV1,
    ) -> Result<Vec<RetainedCompositionItem>, KnotRetainError>;
    fn organize(
        &self,
        _expected_target: &KnotRetainTargetV1,
        _change: OrganizeComposition,
    ) -> Result<CompositionReceipt, KnotRetainError> {
        Err(KnotRetainError(
            "collection organization is unavailable on this destination".into(),
        ))
    }
}
