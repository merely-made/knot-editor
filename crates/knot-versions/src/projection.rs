use super::*;
use kernel::{
    graph::Graph,
    rdf::{HeldIndex, StatementsKey},
};
use mere::{ProjectionSource, RdfSource, dataset::Refresh};
use std::ops::Bound;

/// What a graph says about documents. It follows the graph from edit to edit.
pub(super) struct Projection {
    pub(super) session: Uuid,
    pub(super) author: String,
    pub(super) profiles: BTreeMap<Uuid, serde_json::Value>,
    pub(super) inherited: BTreeMap<Uuid, Option<serde_json::Value>>,
    /// The tiles at each address in the order of their ids, with the resource each one shows.
    pub(super) showings: BTreeMap<Arc<str>, Vec<(Uuid, Option<String>)>>,
    addresses: HashMap<Uuid, Arc<str>>,
    facets: periplus::FacetStore<Uuid>,
    index: HeldIndex,
    read: StatementsKey,
    revision: std::sync::OnceLock<String>,
}

impl Projection {
    pub(super) fn new(session: Uuid, graph: &Graph) -> Self {
        let mut shown = Self {
            session,
            author: graph.write_author().asserter_iri(),
            profiles: BTreeMap::new(),
            inherited: BTreeMap::new(),
            showings: BTreeMap::new(),
            addresses: HashMap::new(),
            facets: Default::default(),
            index: HeldIndex::new(graph),
            read: graph.statements_key(),
            revision: Default::default(),
        };
        shown.read_profiles(graph);
        shown.show_all(graph);
        shown
    }

    /// Reads what changed since the last time, and says whether anything did.
    pub(super) fn follow(&mut self, session: Uuid, graph: &Graph) -> bool {
        let pages = graph.sources_since(self.read);
        let statements = self.index.follow(graph) != Refresh::Current;
        let profiles = self.read_profiles(graph);
        if !statements && !profiles && self.session == session {
            return false;
        }
        match pages {
            Some(pages) => {
                for page in pages {
                    if let ProjectionSource::Node(tile) = page {
                        self.show(graph, tile);
                    }
                }
            },
            None => self.show_all(graph),
        }
        self.read = graph.statements_key();
        self.session = session;
        self.author = graph.write_author().asserter_iri();
        self.revision = Default::default();
        true
    }

    fn read_profiles(&mut self, graph: &Graph) -> bool {
        let note = periplus::FacetId::new(crate::note::FACET);
        let facets = graph.facets();
        let mut changed = false;
        for node in facets.unshared_nodes(&self.facets) {
            let profile = facets.get(node, &note);
            if self.profiles.get(node) == profile {
                continue;
            }
            changed = true;
            match profile {
                Some(profile) => self.profiles.insert(*node, profile.clone()),
                None => self.profiles.remove(node),
            };
        }
        self.facets = facets.clone();
        changed
    }

    fn show_all(&mut self, graph: &Graph) {
        self.showings.clear();
        self.addresses.clear();
        for (_, node) in graph.nodes() {
            self.show(graph, node.id);
        }
    }

    fn show(&mut self, graph: &Graph, tile: Uuid) {
        if let Some(address) = self.addresses.remove(&tile)
            && let Some(tiles) = self.showings.get_mut(&address)
        {
            tiles.retain(|(other, _)| *other != tile);
            if tiles.is_empty() {
                self.showings.remove(&address);
            }
        }
        let Some((key, node)) = graph.get_node_by_id(tile) else {
            return;
        };
        let resource = graph
            .shown_resource_id(key)
            .and_then(|id| graph.resource_graph().resource(id))
            .map(|resource| resource.canonical_iri().to_owned());
        let address: Arc<str> = node.primary_address().as_url_str().into();
        let tiles = self.showings.entry(address.clone()).or_default();
        let at = tiles.partition_point(|(other, _)| *other < tile);
        tiles.insert(at, (tile, resource));
        self.addresses.insert(tile, address);
    }

    /// The session and a digest of its statements, note profiles and tiles.
    pub(super) fn revision(&self) -> String {
        self.revision
            .get_or_init(|| {
                let mut rows: Vec<_> = [View::Live, View::History]
                    .into_iter()
                    .flat_map(|view| self.index.dataset().quads(view).map(move |q| (view, q)))
                    .map(|(view, q)| *Hash::of(format!("{view:?} {q}").as_bytes()).as_bytes())
                    .chain(
                        self.profiles
                            .iter()
                            .map(|(node, value)| *Hash::of(format!("{node} {value}").as_bytes()).as_bytes()),
                    )
                    .chain(
                        self.showings
                            .iter()
                            .map(|shown| *Hash::of(format!("{shown:?}").as_bytes()).as_bytes()),
                    )
                    .collect();
                rows.sort_unstable();
                format!("{}/{}", self.session, Hash::of(rows.as_flattened()).to_hex())
            })
            .clone()
    }

    pub(super) fn showing(
        &self,
        address: &str,
        tile: Option<Uuid>,
    ) -> Result<Option<&(Uuid, Option<String>)>, String> {
        let shown = self.showings.get(address).map_or(&[][..], Vec::as_slice);
        match shown {
            [] => Ok(None),
            [only] => Ok(Some(only)),
            several => several
                .iter()
                .find(|(node, _)| Some(*node) == tile)
                .map(Some)
                .ok_or_else(|| "Several tiles show this document. Open one of them to keep its context.".into()),
        }
    }

    pub(super) fn passages(&self, address: &str) -> Vec<String> {
        let prefix = format!("{address}#");
        self.showings
            .range::<str, _>((Bound::Included(prefix.as_str()), Bound::Unbounded))
            .take_while(|(shown, _)| shown.starts_with(&prefix))
            .flat_map(|(shown, nodes)| {
                std::iter::once(shown.to_string()).chain(nodes.iter().flat_map(|(node, resource)| {
                    std::iter::once(format!("urn:uuid:{node}")).chain(resource.clone())
                }))
            })
            .collect()
    }

    pub(super) fn observe(
        &self,
        keys: &Keys,
        tile: Option<Uuid>,
        document: Uuid,
        generation: u64,
        source: Snapshot,
    ) -> Result<(pandect::document::Capture, Option<Hash>, Hash), String> {
        let graph = self;
        let address = source.address.clone();
        let (showing, resource) = graph
            .showing(&address, tile)?
            .map_or((document, None), |(node, resource)| (*node, resource.clone()));
        let resource = resource.unwrap_or_else(|| address.clone());
        let mut owned_facets = BTreeMap::new();
        let profile = if source.draft_facets_dirty && source.draft_facets.is_none() {
            graph
                .inherited
                .get(&document)
                .map_or_else(|| graph.profiles.get(&showing), Option::as_ref)
        } else {
            graph.profiles.get(&showing)
        };
        if let Some(profile) = profile {
            owned_facets.insert(
                crate::note::FACET.to_string(),
                pandect::document::Part {
                    schema: schema(crate::note::SCHEMA),
                    bytes: serde_json::to_vec(profile).map_err(err)?,
                },
            );
        }
        if let Some(bytes) = source.draft_facets.as_deref() {
            owned_facets = draft::decode(bytes, document)?;
        }
        let showing = format!("urn:uuid:{showing}");
        let passages = graph.passages(&address);
        let endpoints = [&address, &resource, &showing]
            .into_iter()
            .chain(&passages)
            .map(|name| {
                oxrdf::NamedNode::new(name.clone())
                    .map(Into::into)
                    .map_err(err)
            })
            .collect::<Result<HashSet<_>, _>>()?;
        let selection = Selection {
            endpoints,
            identity_predicates: HashSet::from([
                oxrdf::NamedNode::new_unchecked(mere::SCHEMA_NAME),
                oxrdf::NamedNode::new_unchecked(mere::RDFS_LABEL),
            ]),
        };
        let domain = "turnstone.personal".to_string();
        let scope = Scope {
            domain: domain.clone(),
            revision: graph.revision(),
            selection: address.clone(),
            history: false,
            vocabularies: BTreeSet::new(),
        };
        let context = selection.capture(graph.index.dataset(), scope, |_| keys.live())?;
        let format = source.format.media_type();
        let schema = schema(format);
        let result = Hash::of(&source.working);
        let (expected, baseline) = match source.baseline {
            Base::NeverSaved => (None, Baseline::NeverSaved),
            Base::SameAsWorking => (Some(result), Baseline::SameAsWorking),
            Base::Distinct(base) => (
                Some(Hash::of(&base)),
                Baseline::Distinct(Source::single(schema, base)),
            ),
        };
        let binding = Binding {
            document,
            domain,
            generation,
            format: format.into(),
            showing,
            resource,
        };
        let revision = Revision {
            showing: Showing {
                binding: binding.clone(),
                instance: graph.session.to_string(),
            },
            baseline,
            working: Source::single(schema, source.working),
            owned_facets,
            assets: BTreeMap::new(),
        };
        let capture = revision.with_context(context, keys.settings.evidence.revision.clone())?;
        Ok((capture, expected, result))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixture::connected_bridge;
    use kernel::graph::{Graph, apply::add_node};

    fn draft(address: &str) -> Snapshot {
        Snapshot {
            draft_facets: None,
            saved_facets: None,
            draft_facets_dirty: false,
            address: address.into(),
            format: knot_document::DocumentFormat::Markdown,
            working: b"draft".to_vec(),
            baseline: Base::SameAsWorking,
            effects: Default::default(),
        }
    }

    fn revision(bridge: &Versions) -> String {
        bridge.0.lock().unwrap().graph.as_ref().unwrap().revision()
    }

    #[test]
    fn the_revision_names_the_statements_rather_than_the_projection() {
        let dir = tempfile::tempdir().unwrap();
        let bridge = connected_bridge(dir.path());
        let session = Uuid::from_u128(7);
        let mut graph = Graph::new();
        let node = Uuid::from_u128(8);
        add_node(&mut graph, Some(node), "file:///a.md".into(), Default::default());
        bridge.project(session, &graph);
        let first = revision(&bridge);
        bridge.project(Uuid::from_u128(9), &graph);
        assert_ne!(revision(&bridge), first, "another session");
        bridge.project(session, &graph);
        assert_eq!(revision(&bridge), first, "same statements");
        add_node(&mut graph, Some(Uuid::from_u128(10)), "file:///b.md".into(), Default::default());
        bridge.project(session, &graph);
        assert_ne!(revision(&bridge), first);
    }

    #[test]
    fn a_projection_that_follows_its_graph_equals_a_new_one() {
        use kernel::graph::apply::{
            GraphDelta, apply_graph_delta, assert_semantic_predicate_in_scope,
        };
        let session = Uuid::from_u128(7);
        let (mut shared, mut resources, mut notes, mut quiet) = (0, 0, 0, 0);
        for seed in 1..=16_u64 {
            let mut state = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15);
            let mut pick = move |below: u64| {
                state ^= state << 13;
                state ^= state >> 7;
                state ^= state << 17;
                state % below
            };
            let mut graph = Graph::new();
            let mut held = Projection::new(session, &graph);
            for step in 0..60 {
                for _ in 0..pick(4) {
                    let node_id = Uuid::from_u128(1 + u128::from(pick(12)));
                    let address = match pick(3) {
                        0 => format!("file:///{}.md#{}", pick(3), pick(3)),
                        _ => format!("file:///{}.md", pick(6)),
                    };
                    let facet = [crate::note::FACET, "test.other"][pick(2) as usize].to_owned();
                    let delta = match pick(9) {
                        0 => GraphDelta::ReplayRemoveNodeById { node_id },
                        1 | 2 => GraphDelta::ReplaySetNodeUrlById {
                            node_id,
                            new_url: address,
                        },
                        3 => GraphDelta::ReplaySetNodeTitleById {
                            node_id,
                            title: address,
                        },
                        4 => GraphDelta::ReplaySetNodeFacetById {
                            node_id,
                            facet,
                            value: serde_json::json!({ "version": pick(3) }),
                        },
                        5 => GraphDelta::ReplayRemoveNodeFacetById { node_id, facet },
                        6 => {
                            let other = Uuid::from_u128(1 + u128::from(pick(12)));
                            let ends = [node_id, other].map(|id| graph.get_node_key_by_id(id));
                            if let [Some(from), Some(to)] = ends {
                                let next = "https://example.test/vocab#next".to_owned();
                                let at = Default::default();
                                assert_semantic_predicate_in_scope(&mut graph, from, to, next, at);
                            }
                            continue;
                        },
                        _ => GraphDelta::ReplayAddNodeWithIdIfMissing {
                            id: node_id,
                            url: address,
                            position: Default::default(),
                        },
                    };
                    apply_graph_delta(&mut graph, delta);
                }
                let before = held.revision();
                let changed = held.follow(session, &graph);
                let fresh = Projection::new(session, &graph);
                let at = format!("seed {seed} step {step}");
                assert_eq!(held.showings, fresh.showings, "{at}");
                assert_eq!(held.addresses, fresh.addresses, "{at}");
                assert_eq!(held.profiles, fresh.profiles, "{at}");
                assert_eq!(held.revision(), fresh.revision(), "{at}");
                assert!(changed || held.revision() == before, "{at}");
                quiet += usize::from(!changed);
                let tiles = || held.showings.values();
                shared += tiles().filter(|tiles| tiles.len() > 1).count();
                resources += tiles().flatten().filter(|tile| tile.1.is_some()).count();
                notes += held.profiles.len();
            }
        }
        println!("{shared} shared addresses, {resources} resources, {notes} notes, {quiet} quiet");
        assert!(shared > 100 && resources > 100 && notes > 100 && quiet > 100);
    }

    #[test]
    fn two_tiles_on_one_file_keep_the_context_of_the_tile_that_asked() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.md");
        std::fs::write(&path, b"draft").unwrap();
        let address = url::Url::from_file_path(&path).unwrap().to_string();
        let bridge = connected_bridge(dir.path());
        let (one, two, passage) = (Uuid::from_u128(1), Uuid::from_u128(2), Uuid::from_u128(3));
        let mut graph = Graph::new();
        add_node(&mut graph, Some(one), address.clone(), Default::default());
        add_node(&mut graph, Some(two), address.clone(), Default::default());
        add_node(&mut graph, Some(passage), format!("{address}#part"), Default::default());
        add_node(&mut graph, Some(Uuid::from_u128(4)), "https://example.test/b".into(), Default::default());
        let end = |id: Uuid| graph.get_node_key_by_id(id).unwrap();
        let (from, to) = (end(passage), end(Uuid::from_u128(4)));
        let cites = kernel::graph::RelationClaim::of(mere::profile::core::ids::REL_CITES);
        kernel::graph::apply::assert_relation(&mut graph, from, to, cites).unwrap();
        bridge.project(Uuid::from_u128(7), &graph);
        let error = bridge.prepare(&path, draft(&address), Trigger::Manual).err().unwrap();
        assert!(error.starts_with("Several tiles"), "{error}");
        for node in [one, two] {
            let tile = bridge.at_showing(node).unwrap();
            let (id, keys) = tile.prepare(&path, draft(&address), Trigger::Manual).unwrap();
            keys.complete(id).unwrap();
            let kept = keys.historical(id).unwrap();
            assert_eq!(kept.capture().binding.showing, format!("urn:uuid:{node}"));
            let context = keys.open(id).unwrap().1;
            assert!(context.contains("<https://example.test/b>"), "{context}");
        }
    }
}
