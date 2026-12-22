use std::path::PathBuf;

use cambium::{button, div, el, span};

use crate::{KnotDocumentSurfaceState, KnotDocumentView};

#[derive(Default)]
pub(crate) struct CheckpointHistory {
    pub(crate) generation: Option<u64>,
    pub(crate) source_path: Option<PathBuf>,
    pub(crate) document_instance: Option<u64>,
    entries: Option<Vec<(String, String)>>,
    earlier: Vec<crate::EarlierHistory>,
    pub(super) opened: Option<OpenedVersion>,
    pub(super) export: crate::document_version_export::VersionExport,
    pub(super) action_status: Option<String>,
}

pub(super) struct OpenedVersion {
    pub(super) id: String,
    label: String,
    source: Vec<u8>,
    context: String,
    comparison: Option<String>,
    review: Option<RestoreReview>,
}

struct RestoreReview {
    guard: String,
    revision: crate::source_edit::SourceVersion,
}

impl CheckpointHistory {
    pub(crate) fn is_open(&self) -> bool {
        self.entries.is_some() || self.opened.is_some()
    }
}

pub(crate) fn history_button(state: &KnotDocumentSurfaceState) -> Option<KnotDocumentView> {
    state.checkpoints.as_ref()?;
    state.session().source_path()?;
    Some(Box::new(
        button(
            "Version history",
            |state: &mut KnotDocumentSurfaceState, _| open_history(state),
        )
        .attr("class", "knot-document-versions"),
    ))
}

fn open_history(state: &mut KnotDocumentSurfaceState) {
    if !state.history_available() {
        state.checkpoint_status = Some("Version history is unavailable".into());
        return;
    }
    let (Some(hooks), Some(path)) = (&state.checkpoints, state.session().source_path()) else {
        return;
    };
    let generation = hooks.history_generation();
    let outcome =
        hooks
            .histories_to_continue(path)
            .and_then(|earlier| match hooks.versions(path) {
                Err(_) if !earlier.is_empty() => Ok((Vec::new(), earlier)),
                entries => entries.map(|entries| (entries, earlier)),
            });
    match outcome {
        Ok((entries, earlier))
            if hooks.history_available() && hooks.history_generation() == generation =>
        {
            let path = path.to_owned();
            state.history = Default::default();
            state.history.generation = Some(generation);
            state.history.source_path = Some(path);
            state.history.document_instance = Some(state.session().source_version.instance());
            state.history.entries = Some(entries);
            state.history.earlier = earlier;
        },
        Ok(_) => state.checkpoint_status = Some("Version history is unavailable".into()),
        Err(error) => state.checkpoint_status = Some(error),
    }
}

fn choose_history(state: &mut KnotDocumentSurfaceState, guard: Option<&str>) {
    if !state.history_current() {
        return;
    }
    let (Some(hooks), Some(path)) = (&state.checkpoints, state.session().source_path()) else {
        return;
    };
    match hooks.choose_history(path, guard) {
        Ok(()) => {
            state.checkpoint_status = Some(
                if guard.is_some() {
                    "This file continues the chosen history"
                } else {
                    "This file has a separate history"
                }
                .into(),
            );
            open_history(state);
        },
        Err(error) => {
            state.history = Default::default();
            state.checkpoint_status = Some(error);
        },
    }
}

fn earlier_list(state: &KnotDocumentSurfaceState) -> Option<KnotDocumentView> {
    let earlier = &state.history.earlier;
    if earlier.is_empty() {
        return None;
    }
    let rows: Vec<KnotDocumentView> = earlier
        .iter()
        .map(|history| {
            let guard = history.guard.clone();
            Box::new(
                button(
                    format!("Continue this history: {}", history.label),
                    move |state: &mut KnotDocumentSurfaceState, _| {
                        choose_history(state, Some(&guard))
                    },
                )
                .attr("class", "knot-document-continue"),
            ) as KnotDocumentView
        })
        .collect();
    Some(Box::new(div((
        span("This file may belong to an earlier history."),
        rows,
        button(
            "Start a separate history",
            |state: &mut KnotDocumentSurfaceState, _| choose_history(state, None),
        )
        .attr("class", "knot-document-separate"),
    ))))
}

pub(crate) fn version_list(state: &KnotDocumentSurfaceState) -> Option<KnotDocumentView> {
    if !state.history_current() {
        return None;
    }
    let entries = state.history.entries.as_ref()?;
    let rows: Vec<KnotDocumentView> = entries
        .iter()
        .map(|(id, label)| {
            let id = id.clone();
            let title = label.clone();
            Box::new(
                button(
                    format!("Open kept version: {label}"),
                    move |state: &mut KnotDocumentSurfaceState, _| {
                        if !state.history_current() {
                            return;
                        }
                        let Some(hooks) = &state.checkpoints else {
                            return;
                        };
                        match hooks.open_version(&id) {
                            Ok((source, context)) if state.history_current() => {
                                state.history.opened = Some(OpenedVersion {
                                    id: id.clone(),
                                    label: title.clone(),
                                    source,
                                    context,
                                    comparison: None,
                                    review: None,
                                });
                                state.history.export = Default::default();
                                state.history.action_status = None;
                            },
                            Ok(_) => {
                                state.checkpoint_status =
                                    Some("Version history is unavailable".into())
                            },
                            Err(error) => state.checkpoint_status = Some(error),
                        }
                    },
                )
                .attr("class", "knot-document-version"),
            ) as KnotDocumentView
        })
        .collect();
    Some(Box::new(div((
        earlier_list(state),
        entries.is_empty().then(|| span("No kept versions")),
        rows,
        button(
            "Close version history",
            |state: &mut KnotDocumentSurfaceState, _| {
                state.history = Default::default();
            },
        ),
    ))))
}

fn compare_opened(state: &mut KnotDocumentSurfaceState) {
    state.history.action_status = None;
    if let Some(opened) = &mut state.history.opened {
        opened.review = None;
        opened.comparison = None;
    }
    if !state.history_current() {
        return;
    }
    let (Some(hooks), Some(path), Some(opened)) = (
        &state.checkpoints,
        state.session().source_path(),
        &state.history.opened,
    ) else {
        return;
    };
    let revision = state.session().source_version;
    let comparison = hooks.review_version(&opened.id, path, state.session().checkpoint_source());
    if state.history_current()
        && let Some(opened) = &mut state.history.opened
    {
        match comparison {
            Ok((text, guard)) => {
                opened.comparison = Some(text);
                opened.review = guard.map(|guard| RestoreReview { guard, revision });
            },
            Err(error) => opened.comparison = Some(error),
        }
    }
}

fn restore_opened(state: &mut KnotDocumentSurfaceState) -> Result<(), String> {
    if !state.history_current() {
        state.history = Default::default();
        return Err("Version history is unavailable".into());
    }
    let opened = state
        .history
        .opened
        .as_mut()
        .ok_or("No kept version is open")?;
    let review = opened
        .review
        .take()
        .ok_or("Compare with live before restoring")?;
    let id = opened.id.clone();
    state.session().check_restore_draft()?;
    if review.revision != state.session().source_version {
        return Err("The draft changed. Compare with live again before restoring".into());
    }
    let hooks = state
        .checkpoints
        .as_ref()
        .ok_or("Version history is unavailable")?;
    let path = state
        .session()
        .source_path()
        .ok_or("This document has no file")?;
    let (source, facets) = hooks.restore_version(
        &id,
        path,
        state.session().checkpoint_source(),
        &review.guard,
    )?;
    if !state.history_current() {
        state.history = Default::default();
        return Err("Version history is unavailable".into());
    }
    state.session_mut().restore_draft(source, facets)?;
    state.history = Default::default();
    let changed = review.revision != state.session().source_version;
    state.checkpoint_status = Some(
        if changed {
            "Restored to draft. Save separately to write your changes."
        } else {
            "The kept version already matches the draft."
        }
        .into(),
    );
    if changed {
        state.note_accepted_edit();
    }
    Ok(())
}

pub(crate) fn opened_version(state: &KnotDocumentSurfaceState) -> Option<KnotDocumentView> {
    if !state.history_current() {
        return None;
    }
    let version = state.history.opened.as_ref()?;
    let restore = (state.session().check_restore_draft().is_ok()
        && version
            .review
            .as_ref()
            .is_some_and(|review| review.revision == state.session().source_version))
    .then(|| {
        button(
            "Restore to draft",
            |state: &mut KnotDocumentSurfaceState, _| {
                if let Err(error) = restore_opened(state) {
                    if state.history.opened.is_some() {
                        state.history.action_status = Some(error);
                    } else {
                        state.checkpoint_status = Some(error);
                    }
                }
            },
        )
        .attr("class", "knot-document-restore")
    });
    let release = state
        .checkpoints
        .as_ref()
        .is_some_and(|hooks| hooks.can_release_versions())
        .then(|| {
            button(
                "Release version",
                |state: &mut KnotDocumentSurfaceState, _| {
                    if !state.history_current() {
                        return;
                    }
                    let (Some(hooks), Some(version)) = (&state.checkpoints, &state.history.opened)
                    else {
                        return;
                    };
                    match hooks.release_version(&version.id) {
                        Ok(()) => {
                            state.history = Default::default();
                            state.checkpoint_status = Some("Version released".into());
                        },
                        Err(error) => state.history.action_status = Some(error),
                    }
                },
            )
        });
    Some(Box::new(
        el(
            "section",
            (
                span(format!("{} · read-only", version.label)),
                button(
                    "Return to live document",
                    |state: &mut KnotDocumentSurfaceState, _| {
                        state.history.opened = None;
                        state.history.export = Default::default();
                        state.history.action_status = None;
                    },
                ),
                release,
                button(
                    "Compare with live",
                    |state: &mut KnotDocumentSurfaceState, _| compare_opened(state),
                )
                .attr("class", "knot-document-compare"),
                restore,
                el("pre", String::from_utf8_lossy(&version.source).into_owned())
                    .attr("aria-label", "Kept document source"),
                el("pre", version.context.clone()).attr("aria-label", "Kept document context"),
                version.comparison.as_ref().map(|comparison| {
                    el("pre", comparison.clone())
                        .attr("aria-label", "Comparison with live document")
                        .attr("aria-live", "polite")
                }),
                crate::document_version_export::export_view(state),
                state
                    .history
                    .action_status
                    .clone()
                    .map(|status| span(status).attr("aria-live", "polite")),
            ),
        )
        .attr("data-surface", "knot.document.v1"),
    ))
}

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    };

    use super::*;
    use crate::{DocumentCheckpointHooks, KnotDocumentCheckpointSourceV1, KnotDocumentSession};

    struct Lock(AtomicU64);

    impl DocumentCheckpointHooks for Lock {
        fn prepare_save(
            &self,
            _: &Path,
            _: KnotDocumentCheckpointSourceV1,
        ) -> Result<String, String> {
            unreachable!()
        }

        fn finish_save(&self, _: &str, _: bool) -> Result<String, String> {
            unreachable!()
        }

        fn keep(
            &self,
            _: &Path,
            _: KnotDocumentCheckpointSourceV1,
            _: &str,
        ) -> Result<String, String> {
            unreachable!()
        }

        fn history_available(&self) -> bool {
            self.history_generation() % 2 == 0
        }

        fn history_generation(&self) -> u64 {
            self.0.load(Ordering::SeqCst)
        }
    }

    #[test]
    fn locking_while_a_version_is_open_discards_cached_source_and_comparison() {
        let lock = Arc::new(Lock(AtomicU64::new(0)));
        let mut state = KnotDocumentSurfaceState::new(KnotDocumentSession::scratch(
            "memory:checkpoint",
            String::new(),
        ))
        .with_checkpoint_hooks(lock.clone());
        state.history.generation = Some(0);
        state.history.document_instance = Some(state.session().source_version.instance());
        state.history.opened = Some(OpenedVersion {
            id: "version".into(),
            label: "Kept version".into(),
            source: b"private source".to_vec(),
            context: "private context".into(),
            comparison: Some("private comparison".into()),
            review: None,
        });
        assert!(opened_version(&state).is_some());
        lock.0.store(1, Ordering::SeqCst);
        assert!(opened_version(&state).is_none());
        lock.0.store(2, Ordering::SeqCst);
        assert!(opened_version(&state).is_none());
        assert!(state.checkpoint_poll_due());
        state.poll_checkpoints();
        assert!(!state.history.is_open());
        assert!(opened_version(&state).is_none());
    }
}

#[cfg(test)]
#[path = "document_restore_tests.rs"]
mod restore_tests;

#[cfg(test)]
pub(crate) fn set_test_opened(state: &mut KnotDocumentSurfaceState, id: &str) {
    state.history.generation = Some(0);
    state.history.document_instance = Some(state.session().source_version.instance());
    state.history.opened = Some(OpenedVersion {
        id: id.into(),
        label: "Kept version".into(),
        source: b"kept\n".to_vec(),
        context: String::new(),
        comparison: None,
        review: None,
    });
}
