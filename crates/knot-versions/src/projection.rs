use super::*;

pub(super) struct Projection {
    pub(super) session: Uuid,
    pub(super) revision: std::sync::OnceLock<String>,
    pub(super) index: IndexedDataset,
    pub(super) author: String,
    pub(super) profiles: BTreeMap<Uuid, serde_json::Value>,
    pub(super) inherited: BTreeMap<Uuid, Option<serde_json::Value>>,
    pub(super) showings: BTreeMap<String, Vec<(Uuid, Option<String>)>>,
}

impl Projection {
    /// The session and a digest of its statements, note profiles and tiles.
    pub(super) fn revision(&self) -> String {
        self.revision
            .get_or_init(|| {
                let mut rows: Vec<_> = [View::Live, View::History]
                    .into_iter()
                    .flat_map(|view| self.index.quads(view).map(move |q| (view, q)))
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
            .range(prefix.clone()..)
            .take_while(|(shown, _)| shown.starts_with(&prefix))
            .flat_map(|(shown, nodes)| {
                std::iter::once(shown.clone()).chain(nodes.iter().flat_map(|(node, resource)| {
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
        let context = selection.capture(&graph.index, scope, |_| keys.live())?;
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
