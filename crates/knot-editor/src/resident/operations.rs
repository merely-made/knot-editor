use super::*;

impl KnotSyncHost {
    pub async fn open<'a>(
        store: &KnotSyncFileStore,
        binding: impl Into<KnotBinding<'a>>,
        config: KnotSyncHostConfig,
    ) -> Result<Self, KnotSyncHostError> {
        Self::open_inner(store, binding.into(), config, None).await
    }

    pub async fn open_with_evidence<'a>(
        store: &KnotSyncFileStore,
        binding: impl Into<KnotBinding<'a>>,
        config: KnotSyncHostConfig,
        blobs: Arc<BlobStore>,
        max_artifact_bytes: u64,
    ) -> Result<Self, KnotSyncHostError> {
        if store.encryption_profile() != KnotEncryptionProfile::PersonalVaultV1 {
            return Err(KnotSyncHostError::Authority(
                "personal pairing cannot authorize a communal Knot space".into(),
            ));
        }
        let readers = BlobReadAuthorizer::new();
        Self::open_with_scoped_evidence(
            store,
            binding,
            config,
            blobs,
            readers,
            max_artifact_bytes,
        )
        .await
    }

    pub async fn open_with_scoped_evidence<'a>(
        store: &KnotSyncFileStore,
        binding: impl Into<KnotBinding<'a>>,
        config: KnotSyncHostConfig,
        blobs: Arc<BlobStore>,
        readers: BlobReadAuthorizer,
        max_artifact_bytes: u64,
    ) -> Result<Self, KnotSyncHostError> {
        if store.encryption_profile() != KnotEncryptionProfile::PersonalVaultV1 {
            return Err(KnotSyncHostError::Authority(
                "personal pairing cannot authorize a communal Knot space".into(),
            ));
        }
        let scope = BlobScope::new(store.space_id());
        readers.replace_readers(scope, config.authority.evidence_readers());
        let sources = BlobPeerAuthorizer::from_peers(config.authority.evidence_sources());
        Self::open_inner(
            store,
            binding.into(),
            config,
            Some(KnotEvidenceHost {
                store: EvidenceStore::Local { blobs, readers },
                scope,
                sources,
                max_artifact_bytes,
            }),
        )
        .await
    }

    pub async fn open_with_communal_evidence<'a>(
        store: &KnotSyncFileStore,
        binding: impl Into<KnotBinding<'a>>,
        config: KnotSyncHostConfig,
        blobs: Arc<BlobStore>,
        max_artifact_bytes: u64,
    ) -> Result<Self, KnotSyncHostError> {
        if store.encryption_profile() != KnotEncryptionProfile::CommonsDataV1 {
            return Err(KnotSyncHostError::Authority(
                "Gemot authority requires a communal Knot space".into(),
            ));
        }
        if config.authority.source() != KnotAuthoritySource::GemotCapabilities {
            return Err(KnotSyncHostError::Authority(
                "communal Knot host requires Gemot capability authority".into(),
            ));
        }
        if store.admitted_writers() != config.authority.writers().collect::<Vec<_>>() {
            return Err(KnotSyncHostError::Authority(
                "communal store writers do not match materialized Gemot authority".into(),
            ));
        }
        let sources = BlobPeerAuthorizer::from_peers(config.authority.evidence_sources());
        let scope = BlobScope::new(store.space_id());
        let readers = BlobReadAuthorizer::new();
        readers.replace_readers(scope, config.authority.evidence_readers());
        Self::open_inner(
            store,
            binding.into(),
            config,
            Some(KnotEvidenceHost {
                store: EvidenceStore::Local { blobs, readers },
                scope,
                sources,
                max_artifact_bytes,
            }),
        )
        .await
    }

    #[cfg(feature = "door-custody")]
    pub async fn open_with_door_evidence<'a>(
        store: &KnotSyncFileStore,
        binding: impl Into<KnotBinding<'a>>,
        config: KnotSyncHostConfig,
        custody: Arc<door_evidence::DoorEvidence>,
        max_artifact_bytes: u64,
    ) -> Result<Self, KnotSyncHostError> {
        if store.encryption_profile() != KnotEncryptionProfile::PersonalVaultV1 {
            return Err(KnotSyncHostError::Authority(
                "personal pairing cannot authorize a communal Knot space".into(),
            ));
        }
        let scope = BlobScope::new(store.space_id());
        let readers: Vec<[u8; 32]> = config.authority.evidence_readers().into_iter().collect();
        custody
            .replace_readers(&readers)
            .await
            .map_err(KnotSyncHostError::EvidenceBlob)?;
        let sources = BlobPeerAuthorizer::from_peers(config.authority.evidence_sources());
        Self::open_inner(
            store,
            binding.into(),
            config,
            Some(KnotEvidenceHost {
                store: EvidenceStore::Door(custody),
                scope,
                sources,
                max_artifact_bytes,
            }),
        )
        .await
    }

    pub(super) async fn open_inner(
        store: &KnotSyncFileStore,
        binding: KnotBinding<'_>,
        config: KnotSyncHostConfig,
        evidence: Option<KnotEvidenceHost>,
    ) -> Result<Self, KnotSyncHostError> {
        validate_authority_source(store.encryption_profile(), config.authority.source())?;
        let mut builder = binding.builder();
        let listed = match binding {
            KnotBinding::Seed(_) => None,
            KnotBinding::Listed(device) => Some(Arc::new(ListedDoor::new(device))),
        };
        if let Some(evidence) = &evidence {
            builder = match &evidence.store {
                EvidenceStore::Local { blobs, readers } => {
                    builder.scoped_blobs(blobs, evidence.scope, readers.clone())
                },
                #[cfg(feature = "door-custody")]
                EvidenceStore::Door(door) => builder.scoped_source(door.source(), evidence.scope),
            };
        }
        let network = OverlayHost::bind(
            builder,
            IrohOverlay::builder().gossip(),
            sync_overlay_topic(store.space_id()),
            &HostPolicy {
                relay_urls: config.relay_urls,
                ..HostPolicy::default()
            },
        )
        .await
        .map_err(|error| KnotSyncHostError::Transport(error.to_string()))?;
        let dial: Vec<[u8; 32]> = match &listed {
            Some(_) => config.authority.carriers().collect(),
            None => config.authority.writers().collect(),
        };
        network
            .seed_peers(dial)
            .await
            .map_err(|error| KnotSyncHostError::Transport(error.to_string()))?;

        for (expected, hint) in config.authority.route_hints() {
            match network.add_peer_ticket(hint).await {
                Ok(peer) if peer.to_bytes() == *expected => {},
                Ok(peer) => tracing::warn!(
                    expected = %crate::hex32(expected),
                    actual = %crate::hex32(&peer.to_bytes()),
                    "a stored dial hint named another peer; skipping it"
                ),
                Err(error) => tracing::warn!(
                    %error,
                    "a stored dial hint was unusable; skipping it"
                ),
            }
        }

        let (endpoint, gossip) = network
            .overlay()
            .space_parts()
            .ok_or_else(|| KnotSyncHostError::Transport("gossip is unavailable".into()))?;
        let joined = Self::join_space(store, &endpoint, &gossip, listed.as_ref()).await?;
        let host = Self {
            joined,
            network,
            store: store.clone(),
            space_id: store.space_id(),
            evidence,
            authority: config.authority,
            listed,
        };
        host.apply_listed(true).await?;
        Ok(host)
    }

    pub fn node_id(&self) -> [u8; 32] {
        self.network.local_peer_id().to_bytes()
    }

    pub fn space_id(&self) -> [u8; 32] {
        self.space_id
    }

    pub fn sync_status(&self) -> SyncStatus {
        self.joined.sync_status()
    }

    pub async fn close(self) -> Result<(), KnotSyncHostError> {
        let Self {
            joined, network, ..
        } = self;
        joined.leave_and_wait().await?;
        network
            .close()
            .await
            .map_err(|error| KnotSyncHostError::Transport(error.to_string()))
    }

    pub fn evidence_authorizer(&self) -> Option<BlobReadAuthorizer> {
        self.evidence.as_ref().and_then(|evidence| match &evidence.store {
            EvidenceStore::Local { readers, .. } => Some(readers.clone()),
            #[cfg(feature = "door-custody")]
            EvidenceStore::Door(_) => None,
        })
    }

    pub fn retain_evidence_custody(
        &self,
        reference: &KnotClipEvidenceRef,
    ) -> Result<bool, KnotSyncHostError> {
        let evidence = self
            .evidence
            .as_ref()
            .ok_or_else(|| KnotSyncHostError::EvidenceBlob("blob serving is disabled".into()))?;
        let hash = reference
            .blob_hash()
            .map_err(KnotSyncHostError::EvidenceReference)?;
        match &evidence.store {
            EvidenceStore::Local { readers, .. } => Ok(readers.retain(evidence.scope, hash)),
            #[cfg(feature = "door-custody")]
            EvidenceStore::Door(_) => Err(KnotSyncHostError::EvidenceBlob(
                "door-backed custody retains through retain_evidence".into(),
            )),
        }
    }

    pub async fn retain_evidence(
        &self,
        reference: &KnotClipEvidenceRef,
    ) -> Result<bool, KnotSyncHostError> {
        let evidence = self
            .evidence
            .as_ref()
            .ok_or_else(|| KnotSyncHostError::EvidenceBlob("blob serving is disabled".into()))?;
        let hash = reference
            .blob_hash()
            .map_err(KnotSyncHostError::EvidenceReference)?;
        evidence
            .retain(hash)
            .await
            .map_err(KnotSyncHostError::EvidenceBlob)
    }

    pub fn authority_revision(&self) -> [u8; 32] {
        self.authority.revision()
    }

    pub async fn apply_authority(
        &mut self,
        next: KnotSpaceAuthoritySnapshot,
    ) -> Result<bool, KnotSyncHostError> {
        validate_authority_source(self.store.encryption_profile(), next.source())?;
        if self.authority.revision() == next.revision() {
            return Ok(false);
        }

        let previous_writers = self.authority.writers().collect::<BTreeSet<_>>();
        let next_writers = next.writers().collect::<BTreeSet<_>>();
        let (previous_dialled, next_dialled) = (self.dialled(&self.authority), self.dialled(&next));
        match next.source() {
            KnotAuthoritySource::PersonalPairing => {
                for writer in previous_writers.difference(&next_writers) {
                    self.store.deny_writer(writer);
                }
                for writer in next_writers.difference(&previous_writers).copied() {
                    self.store.admit_writer(writer);
                }
            },
            KnotAuthoritySource::GemotCapabilities => {
                self.store
                    .replace_admitted_writers(next_writers.iter().copied());
            },
        }
        if let Some(evidence) = &self.evidence {
            evidence
                .replace_readers(next.evidence_readers())
                .await
                .map_err(KnotSyncHostError::EvidenceBlob)?;
            evidence.sources.replace(next.evidence_sources());
        }

        for writer in previous_dialled.difference(&next_dialled).copied() {
            if let Err(error) = self.network.remove_peer(writer).await {
                tracing::warn!(
                    %error,
                    writer = %crate::hex32(&writer),
                    "authority was revoked but its stale route could not be detached"
                );
            }
        }
        for writer in next_dialled.difference(&previous_dialled).copied() {
            if let Err(error) = self.network.add_peer(writer).await {
                tracing::warn!(
                    %error,
                    writer = %crate::hex32(&writer),
                    "authority was granted but its route is not yet available"
                );
            }
        }
        for (expected, hint) in next.route_hints() {
            match self.network.add_peer_ticket(hint).await {
                Ok(peer) if peer.to_bytes() == *expected => {},
                Ok(peer) => tracing::warn!(
                    expected = %crate::hex32(expected),
                    actual = %crate::hex32(&peer.to_bytes()),
                    "an authority route hint named another peer; ignoring the route"
                ),
                Err(error) => tracing::warn!(
                    %error,
                    "an authority route hint was unavailable; authority still applied"
                ),
            }
        }
        self.authority = next;
        self.apply_listed(true).await?;
        Ok(true)
    }

    pub async fn read_evidence(
        &self,
        reference: &KnotClipEvidenceRef,
    ) -> Result<Vec<u8>, KnotSyncHostError> {
        let evidence = self
            .evidence
            .as_ref()
            .ok_or_else(|| KnotSyncHostError::EvidenceBlob("blob serving is disabled".into()))?;
        if reference.byte_size > evidence.max_artifact_bytes {
            return Err(KnotSyncHostError::EvidenceTooLarge {
                actual: reference.byte_size,
                limit: evidence.max_artifact_bytes,
            });
        }
        let hash = reference
            .blob_hash()
            .map_err(KnotSyncHostError::EvidenceReference)?;
        let bytes = evidence
            .get(hash)
            .await
            .map_err(KnotSyncHostError::EvidenceBlob)?;
        reference
            .verify_bytes(&bytes)
            .map_err(KnotSyncHostError::EvidenceReference)?;
        Ok(bytes)
    }

    pub async fn fetch_evidence(
        &self,
        reference: &KnotClipEvidenceRef,
        writer: [u8; 32],
    ) -> Result<KnotEvidenceFetchReceipt, KnotSyncHostError> {
        let evidence = self
            .evidence
            .as_ref()
            .ok_or_else(|| KnotSyncHostError::EvidenceBlob("blob serving is disabled".into()))?;
        if !evidence.sources.allows(&writer) {
            return Err(KnotSyncHostError::EvidenceUnauthorized);
        }
        if reference.byte_size > evidence.max_artifact_bytes {
            return Err(KnotSyncHostError::EvidenceTooLarge {
                actual: reference.byte_size,
                limit: evidence.max_artifact_bytes,
            });
        }
        let hash = reference
            .blob_hash()
            .map_err(KnotSyncHostError::EvidenceReference)?;
        if evidence
            .has(hash)
            .await
            .map_err(KnotSyncHostError::EvidenceBlob)?
        {
            self.read_evidence(reference).await?;
            evidence.retain(hash).await.map_err(KnotSyncHostError::EvidenceBlob)?;
            return Ok(KnotEvidenceFetchReceipt {
                reference: reference.clone(),
                status: KnotEvidenceFetchStatus::AlreadyPresent,
            });
        }
        let peer = PeerID::from_bytes(&writer)
            .map_err(|error| KnotSyncHostError::EvidenceBlob(error.to_string()))?;
        let tag = evidence_tag(self.space_id, reference);
        evidence
            .fetch(self.network.carrier(), peer, hash, &tag)
            .await
            .map_err(KnotSyncHostError::EvidenceBlob)?;
        if let Err(error) = self.read_evidence(reference).await {
            evidence.discard(&tag).await;
            return Err(error);
        }
        evidence.retain(hash).await.map_err(KnotSyncHostError::EvidenceBlob)?;
        Ok(KnotEvidenceFetchReceipt {
            reference: reference.clone(),
            status: KnotEvidenceFetchStatus::Fetched,
        })
    }

    pub async fn fetch_document_evidence(
        &self,
        document: &VaultDocument,
        writer: [u8; 32],
    ) -> Result<Vec<KnotEvidenceFetchReceipt>, KnotSyncHostError> {
        let references = clip_evidence_references(&document.body)
            .map_err(KnotSyncHostError::EvidenceReference)?;
        let mut receipts = Vec::with_capacity(references.len());
        for reference in references {
            receipts.push(self.fetch_evidence(&reference, writer).await?);
        }
        Ok(receipts)
    }

    pub async fn ticket(&self) -> Result<String, KnotSyncHostError> {
        self.network
            .ticket()
            .await
            .map_err(|error| KnotSyncHostError::Transport(error.to_string()))
    }

    pub async fn known_peers(&self) -> Result<Vec<KnownPeer>, KnotSyncHostError> {
        self.network
            .known_peers()
            .await
            .map_err(|error| KnotSyncHostError::Transport(error.to_string()))
    }

    pub async fn peer_ticket(&self, writer: [u8; 32]) -> Result<Option<String>, KnotSyncHostError> {
        self.network
            .peer_ticket(writer)
            .await
            .map_err(|error| KnotSyncHostError::Transport(error.to_string()))
    }

    pub async fn refresh_dial_hints(&self, settings_file: &std::path::Path) {
        let peers = match self.known_peers().await {
            Ok(peers) => peers,
            Err(error) => {
                tracing::warn!(%error, "could not read the peer directory");
                return;
            },
        };

        for writer in writers_to_refresh(&peers) {
            let ticket = match self.peer_ticket(writer).await {
                Ok(Some(ticket)) => ticket,
                Ok(None) => continue,
                Err(error) => {
                    tracing::warn!(%error, "could not read a peer's current address");
                    continue;
                },
            };
            if self.authority.route_hint(&writer) == Some(ticket.as_str()) {
                continue;
            }
            let mut latest = match crate::KnotSettings::load(settings_file) {
                Ok(latest) => latest,
                Err(error) => {
                    tracing::warn!(%error, "could not reload settings to refresh a hint");
                    continue;
                },
            };
            let Some(live) = latest.sync.as_mut() else {
                continue;
            };
            if !live.remember_endpoint(writer, &ticket) {
                continue;
            }
            match latest.save(settings_file) {
                Ok(()) => tracing::info!(
                    writer = %crate::hex32(&writer),
                    "recorded a fresh dial hint for a connected device"
                ),
                Err(error) => tracing::warn!(%error, "could not persist a refreshed dial hint"),
            }
        }
    }
}
