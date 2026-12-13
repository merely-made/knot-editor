// Copyright 2026 Mark Alan Boykin
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
// SPDX-License-Identifier: MPL-2.0

use std::path::Path;

use cambium::{TextInput, button, div, el, lens, span, textarea_typed};

use crate::{KnotDocumentSurfaceState, KnotDocumentView};

#[derive(Default)]
pub(crate) struct CheckpointHistory {
    pub(crate) generation: Option<u64>,
    entries: Option<Vec<(String, String)>>,
    opened: Option<OpenedVersion>,
    export_path: TextInput,
    export_status: Option<String>,
}

struct OpenedVersion {
    id: String,
    label: String,
    source: Vec<u8>,
    context: String,
    comparison: Option<String>,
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
            |state: &mut KnotDocumentSurfaceState, _| {
                if !state.history_available() {
                    state.checkpoint_status = Some("Version history is unavailable".into());
                    return;
                }
                let (Some(hooks), Some(path)) = (&state.checkpoints, state.session().source_path())
                else {
                    return;
                };
                let generation = hooks.history_generation();
                match hooks.versions(path) {
                    Ok(entries)
                        if hooks.history_available()
                            && hooks.history_generation() == generation =>
                    {
                        state.history = Default::default();
                        state.history.generation = Some(generation);
                        state.history.entries = Some(entries);
                    },
                    Ok(_) => {
                        state.checkpoint_status = Some("Version history is unavailable".into())
                    },
                    Err(error) => state.checkpoint_status = Some(error),
                }
            },
        )
        .attr("class", "knot-document-versions"),
    ))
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
                                });
                                state.history.export_path = TextInput::default();
                                state.history.export_status = None;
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
        entries.is_empty().then(|| span("No kept versions")),
        rows,
        button(
            "Close version history",
            |state: &mut KnotDocumentSurfaceState, _| {
                state.history.entries = None;
            },
        ),
    ))))
}

pub(crate) fn opened_version(state: &KnotDocumentSurfaceState) -> Option<KnotDocumentView> {
    if !state.history_current() {
        return None;
    }
    let version = state.history.opened.as_ref()?;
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
                            state.history.opened = None;
                            state.history.entries = None;
                            state.checkpoint_status = Some("Version released".into());
                        },
                        Err(error) => state.history.export_status = Some(error),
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
                    },
                ),
                release,
                button(
                    "Compare with live",
                    |state: &mut KnotDocumentSurfaceState, _| {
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
                        let comparison = hooks
                            .compare_version(&opened.id, path, state.session().checkpoint_source())
                            .unwrap_or_else(|error| error);
                        if state.history_current()
                            && let Some(opened) = &mut state.history.opened
                        {
                            opened.comparison = Some(comparison);
                        }
                    },
                ),
                el("pre", String::from_utf8_lossy(&version.source).into_owned())
                    .attr("aria-label", "Kept document source"),
                el("pre", version.context.clone()).attr("aria-label", "Kept document context"),
                version.comparison.as_ref().map(|comparison| {
                    el("pre", comparison.clone())
                        .attr("aria-label", "Comparison with live document")
                        .attr("aria-live", "polite")
                }),
                div((
                    lens(
                        |input: &mut TextInput| {
                            textarea_typed(input).attr("aria-label", "New file path")
                        },
                        |state: &mut KnotDocumentSurfaceState| &mut state.history.export_path,
                    ),
                    button("Export file", |state: &mut KnotDocumentSurfaceState, _| {
                        if !state.history_current() {
                            return;
                        }
                        let Some(version) = &state.history.opened else {
                            return;
                        };
                        let path = Path::new(state.history.export_path.text().trim());
                        let status = if crate::is_retired_knot_path(path) {
                            crate::RETIRED_KNOT_FORMAT.into()
                        } else if !crate::DocumentFormat::from_path(path)
                            .is_some_and(|format| format != crate::DocumentFormat::Json)
                        {
                            "Enter a new native document path".into()
                        } else {
                            match crate::writer::create_bytes_new(path, &version.source) {
                                Ok(()) => "Exported the exact source".into(),
                                Err(error) => error,
                            }
                        };
                        state.history.export_status = Some(status);
                    }),
                    state
                        .history
                        .export_status
                        .clone()
                        .map(|status| span(status).attr("aria-live", "polite")),
                )),
            ),
        )
        .attr("data-surface", "knot.document.v1"),
    ))
}

#[cfg(test)]
mod tests {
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
        state.history.opened = Some(OpenedVersion {
            id: "version".into(),
            label: "Kept version".into(),
            source: b"private source".to_vec(),
            context: "private context".into(),
            comparison: Some("private comparison".into()),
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
