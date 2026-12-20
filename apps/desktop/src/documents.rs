use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;

use workbench::{
    ContentSource, Edge, Tile, TileEvent, TileId, TileTree, Workspace, WorkspaceEvent,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct DocKey(pub u64);

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SiteKey(pub u64);

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DocIdentity {
    Catalog(String),
    Path(PathBuf),
    Scratch,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReadingKind {
    Outline,
    Preview,
    Folded,
    Readings,
    Changes,
    Links,
    Submit,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TileRole {
    Document(DocKey),
    Reading {
        kind: ReadingKind,
        pinned: Option<DocKey>,
    },
    Navigator,
    Graph,
    Metadata {
        site: SiteKey,
        page: String,
    },
    Site(SiteKey),
}

pub const TILE_KIND: &str = "knot";

const GRAPH_TILE_ID: TileId = TileId(u64::MAX);
pub(crate) const GRAPH_TILE_ID_ATTR: &str = "18446744073709551615";

pub const NAVIGATOR_SHARE: f32 = 0.25;

struct Entry<D> {
    identity: DocIdentity,
    tile: TileId,
    doc: D,
}

pub struct DocumentWorkspace<D> {
    entries: BTreeMap<DocKey, Entry<D>>,
    roles: HashMap<TileId, TileRole>,
    workspace: Workspace,
    forme: Option<crate::workspace_forme::WorkspaceForme>,
    scratch_scope: uuid::Uuid,
    focused: Option<DocKey>,
    last_reading: Option<TileId>,
    next_doc: u64,
    next_tile: u64,
}

impl<D> Default for DocumentWorkspace<D> {
    fn default() -> Self {
        Self::new()
    }
}

impl<D> DocumentWorkspace<D> {
    pub fn new() -> Self {
        Self {
            entries: BTreeMap::new(),
            roles: HashMap::new(),
            workspace: Workspace::new(TileTree::stack(Vec::new(), 0)),
            forme: None,
            scratch_scope: uuid::Uuid::new_v4(),
            focused: None,
            last_reading: None,
            next_doc: 1,
            next_tile: 1,
        }
    }

    pub fn workspace(&self) -> &Workspace {
        self.forme
            .as_ref()
            .filter(|forme| forme.scope == self.forme_scope())
            .map_or(&self.workspace, |forme| &forme.preview)
    }

    pub fn open(
        &mut self,
        identity: DocIdentity,
        title: impl Into<String>,
        doc: D,
    ) -> (DocKey, bool) {
        if let Some(key) = self.find(&identity) {
            self.focus(key);
            return (key, false);
        }
        let key = DocKey(self.next_doc);
        self.next_doc += 1;
        let tile = self.mint_tile(title.into(), TileRole::Document(key));
        let id = tile.id;
        self.place_document_tile(tile);
        self.entries.insert(
            key,
            Entry {
                identity,
                tile: id,
                doc,
            },
        );
        self.focus(key);
        (key, true)
    }

    pub fn find(&self, identity: &DocIdentity) -> Option<DocKey> {
        if *identity == DocIdentity::Scratch {
            return None;
        }
        self.entries
            .iter()
            .find(|(_, entry)| entry.identity == *identity)
            .map(|(key, _)| *key)
    }

    pub fn focus(&mut self, key: DocKey) {
        if let Some(entry) = self.entries.get(&key) {
            if let Some(forme) = self.forme.as_mut() {
                let _ = forme.edit(&WorkspaceEvent::Tile(TileEvent::Activated(entry.tile)));
            }
            self.workspace
                .apply(&WorkspaceEvent::Tile(TileEvent::Activated(entry.tile)));
            self.focused = Some(key);
        }
    }

    pub fn focused(&self) -> Option<DocKey> {
        self.focused
    }

    pub fn doc(&self, key: DocKey) -> Option<&D> {
        self.entries.get(&key).map(|entry| &entry.doc)
    }

    pub fn doc_mut(&mut self, key: DocKey) -> Option<&mut D> {
        self.entries.get_mut(&key).map(|entry| &mut entry.doc)
    }

    pub fn docs(&self) -> impl Iterator<Item = (DocKey, &D)> {
        self.entries.iter().map(|(key, entry)| (*key, &entry.doc))
    }

    pub fn docs_mut(&mut self) -> impl Iterator<Item = (DocKey, &mut D)> {
        self.entries
            .iter_mut()
            .map(|(key, entry)| (*key, &mut entry.doc))
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn identity(&self, key: DocKey) -> Option<&DocIdentity> {
        self.entries.get(&key).map(|entry| &entry.identity)
    }

    pub fn set_identity(&mut self, key: DocKey, identity: DocIdentity) {
        if let Some(entry) = self.entries.get_mut(&key) {
            entry.identity = identity;
        }
    }

    pub fn set_title(&mut self, key: DocKey, title: impl Into<String>) {
        let title = title.into();
        if let Some(id) = self.tile_of(key) {
            if let Some(forme) = self.forme.as_mut() {
                if let Some(tile) = forme.preview.tiled_mut().tile_mut(id) {
                    tile.title = title.clone();
                }
            }
        }
        if let Some(tile) = self.tile_of(key)
            && let Some(tile) = self.workspace.tiled_mut().tile_mut(tile)
        {
            tile.title = title.into();
        }
    }

    pub fn tile_of(&self, key: DocKey) -> Option<TileId> {
        self.entries.get(&key).map(|entry| entry.tile)
    }

    pub fn active_tile_in_stack(&self, key: DocKey) -> Option<TileId> {
        fn active(tree: &TileTree, target: TileId) -> Option<TileId> {
            match tree {
                TileTree::Stack(stack) if stack.tabs.iter().any(|tile| tile.id == target) => {
                    stack.tabs.get(stack.active).map(|tile| tile.id)
                },
                TileTree::Stack(_) => None,
                TileTree::Split { children, .. } => children
                    .iter()
                    .find_map(|branch| active(&branch.tree, target)),
            }
        }
        active(self.workspace.tiled(), self.tile_of(key)?)
    }

    pub fn role(&self, tile: TileId) -> Option<&TileRole> {
        self.roles.get(&tile)
    }

    pub fn document_for(&self, tile: TileId) -> Option<DocKey> {
        match self.roles.get(&tile)? {
            TileRole::Document(key) => Some(*key),
            TileRole::Reading { pinned, .. } => pinned.or(self.focused),
            TileRole::Navigator
            | TileRole::Graph
            | TileRole::Metadata { .. }
            | TileRole::Site(_) => None,
        }
    }

    pub fn activate(&mut self, tile: TileId) {
        if let Some(forme) = self.forme.as_mut() {
            let _ = forme.edit(&WorkspaceEvent::Tile(TileEvent::Activated(tile)));
        }
        self.workspace
            .apply(&WorkspaceEvent::Tile(TileEvent::Activated(tile)));
        match self.roles.get(&tile) {
            Some(TileRole::Document(key)) => self.focused = Some(*key),
            Some(TileRole::Reading { .. }) => self.last_reading = Some(tile),
            _ => {},
        }
    }
}

fn set_stack_share(tree: &mut TileTree, tile: TileId, share: f32) -> bool {
    let TileTree::Split { children, .. } = tree else {
        return false;
    };
    let holds = |branch: &workbench::TileBranch| matches!(&branch.tree, TileTree::Stack(stack) if stack.tabs.iter().any(|t| t.id == tile));
    let Some(index) = children.iter().position(holds) else {
        return children
            .iter_mut()
            .any(|branch| set_stack_share(&mut branch.tree, tile, share));
    };
    let rest: f32 = children
        .iter()
        .enumerate()
        .filter(|(i, _)| *i != index)
        .map(|(_, branch)| branch.fraction)
        .sum();
    let siblings = (children.len() - 1).max(1) as f32;
    for (i, branch) in children.iter_mut().enumerate() {
        branch.fraction = if i == index {
            share
        } else if rest > f32::EPSILON {
            branch.fraction / rest * (1.0 - share)
        } else {
            (1.0 - share) / siblings
        };
    }
    true
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod forme_adoption_tests;

mod forme;

mod projections;

mod tiles;
