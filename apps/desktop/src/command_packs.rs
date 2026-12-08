// Copyright 2026 Mark Alan Boykin
// SPDX-License-Identifier: MPL-2.0

//! Lua command packs as writer-invoked macros (macro packs MP2; D1, D3, D5).
//!
//! Knot keeps its own installed-pack list under `<data root>/command-packs`
//! through Graphshell's shared `PackHost`. It offers packs exactly one host
//! command, `knot.source.edit`, declared `DomainTruth`. A run reads a copy of
//! the focused document's source and returns edit requests; Knot decodes them,
//! builds one proposal against the snapshot captured at invocation, and the
//! document applies it as one undo step after rechecking authority, stamp and
//! bytes. A macro never saves and nothing runs a pack but the writer's command.

use std::collections::{BTreeMap, VecDeque};
use std::path::Path;

use cambium::{Command, CommandSet, EffectClass, Invocation, TextInput};
use command_packs::{CommandContext, Level, PackHost, PackLimits, ScriptValue};
use knot_document::{EditReceipt, KnotDocumentWritePostureV1, TextEdit};

use crate::workspace::DesktopState;

mod view;
pub(crate) use view::panel;

/// The palette target a pack command names to appear in Knot.
pub(crate) const KNOT_TARGET: &str = "knot";
/// The argument schema of the invocations a run collects.
pub(crate) const SCHEMA: &str = "knot.pack/v1";
/// The one host command offered to packs: replace a byte range of the source.
pub(crate) const SOURCE_EDIT: &str = "knot.source.edit";
const LOG: usize = 32;

/// One accepted macro application, as the panel's history shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct PackApplication {
    pub pack: String,
    pub command: String,
    /// Lowercase hex SHA-256 of the Lua text that ran.
    pub source_sha256: String,
    pub level: Level,
    /// The catalog file id, else the document address.
    pub document: String,
    pub receipt: EditReceipt,
}

/// Knot's command packs: the shared host when a data folder exists, the
/// panel's state and the bounded provenance log.
pub(crate) struct PackState {
    host: Option<PackHost>,
    unavailable: String,
    pub(crate) panel_open: bool,
    pub(crate) install_path: TextInput,
    log: VecDeque<PackApplication>,
}

impl Default for PackState {
    fn default() -> Self {
        Self {
            host: None,
            unavailable: "Command packs need a local data folder; none is configured.".into(),
            panel_open: false,
            install_path: TextInput::default(),
            log: VecDeque::new(),
        }
    }
}

/// The commands Knot offers packs (D1).
fn offered() -> CommandSet {
    let mut set = CommandSet::new();
    set.register(Command::new(
        SOURCE_EDIT,
        "Edit the source",
        "knot",
        EffectClass::DomainTruth,
    ));
    set
}

impl PackState {
    /// Packs over `data_root/command-packs`, reinstalling the saved list.
    pub(crate) fn open(data_root: &Path) -> Self {
        let host = PackHost::open(data_root, SCHEMA);
        host.offer(&offered());
        Self {
            host: Some(host),
            ..Self::default()
        }
    }

    pub(crate) fn host(&self) -> Result<&PackHost, &str> {
        self.host.as_ref().ok_or(self.unavailable.as_str())
    }

    /// The pack commands on Knot's palette, by id.
    pub(crate) fn commands(&self) -> Vec<Command> {
        self.host
            .as_ref()
            .map(|host| host.commands_for(KNOT_TARGET))
            .unwrap_or_default()
    }

    /// Recent applications, newest first.
    pub(crate) fn applications(&self) -> impl Iterator<Item = &PackApplication> {
        self.log.iter()
    }

    fn record(&mut self, application: PackApplication) {
        self.log.push_front(application);
        self.log.truncate(LOG);
    }
}

/// Decode the requests of one run into edits of `source` (schema
/// `knot.pack/v1`: `"<start> <end>\n<replacement>"`, UTF-8 byte offsets). Any
/// malformed request refuses the whole run, naming it by its 1-based index.
pub(crate) fn decode(invocations: &[Invocation], source: &str) -> Result<Vec<TextEdit>, String> {
    invocations
        .iter()
        .enumerate()
        .map(|(index, invocation)| {
            let n = index + 1;
            if invocation.id != SOURCE_EDIT {
                return Err(format!("edit {n}: {} is not {SOURCE_EDIT}", invocation.id));
            }
            let bytes = &invocation.arguments;
            let split = bytes
                .iter()
                .position(|byte| *byte == b'\n')
                .ok_or_else(|| format!("edit {n}: no \"<start> <end>\" header line"))?;
            let header = std::str::from_utf8(&bytes[..split])
                .ok()
                .and_then(|header| header.split_once(' '))
                .and_then(|(start, end)| Some((offset(start)?, offset(end)?)))
                .ok_or_else(|| {
                    format!("edit {n}: the header is not two decimal byte offsets")
                })?;
            let (start, end) = header;
            if start > end || end > source.len() {
                return Err(format!(
                    "edit {n}: {start}..{end} is outside the {}-byte source",
                    source.len()
                ));
            }
            if !source.is_char_boundary(start) || !source.is_char_boundary(end) {
                return Err(format!("edit {n}: {start}..{end} splits a character"));
            }
            let text = String::from_utf8(bytes[split + 1..].to_vec())
                .map_err(|_| format!("edit {n}: the replacement is not UTF-8"))?;
            Ok(TextEdit { start, end, text })
        })
        .collect()
}

fn offset(text: &str) -> Option<usize> {
    (!text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit()))
        .then(|| text.parse().ok())
        .flatten()
}

/// Name the runner's limits when a refusal is theirs.
fn explain_limits(line: String) -> String {
    if line.contains("invocation limit") || line.contains("argument byte limit") {
        let limits = PackLimits::default().commands;
        format!(
            "{line} (a run may make at most {} edits carrying {} bytes in all)",
            limits.max_invocations, limits.max_argument_bytes
        )
    } else {
        line
    }
}

fn text(value: impl Into<String>) -> ScriptValue {
    ScriptValue::Str(value.into())
}

impl DesktopState {
    /// Why the focused document cannot take a macro, if it cannot.
    pub(crate) fn pack_target_unavailable(&self) -> Option<&'static str> {
        if self.focused_key().is_none() {
            return Some("No document is open.");
        }
        (self.document().snapshot().write_posture == KnotDocumentWritePostureV1::ReadOnly)
            .then_some("This document is read-only.")
    }

    /// Run pack command `id` over the focused document and apply what it asks
    /// as one undo step, or refuse with the reason and change nothing.
    pub(crate) fn run_pack_command(&mut self, id: &str) {
        if let Err(reason) = self.try_run_pack_command(id) {
            if let Ok(host) = self.packs.host()
                && !reason.starts_with(id)
            {
                host.note_refusal(format!("{id} refused: {reason}"));
            }
            self.message = Some(reason);
        }
    }

    fn try_run_pack_command(&mut self, id: &str) -> Result<(), String> {
        if let Some(reason) = self.pack_target_unavailable() {
            return Err(reason.into());
        }
        let session = self.document().session();
        let base = session.source_snapshot();
        let snapshot = session.snapshot();
        let selection = snapshot.selection;
        let document = self
            .entry()
            .catalog_id
            .clone()
            .unwrap_or_else(|| snapshot.source.address.clone());
        let selection_value = ScriptValue::Map(BTreeMap::from([
            ("anchor".into(), ScriptValue::Int(selection.anchor.byte as i64)),
            ("focus".into(), ScriptValue::Int(selection.focus.byte as i64)),
        ]));
        let context = CommandContext::new()
            .with_focus("knot.document", Some(document.clone()))
            .with_extension("knot.source", text(base.source()))
            .with_extension("knot.selection", selection_value)
            .with_extension(
                "knot.format",
                text(format!("{:?}", snapshot.format).to_lowercase()),
            )
            .with_extension("knot.address", text(snapshot.source.address.clone()));
        let host = self.packs.host()?;
        let run = host
            .run_detailed(id, &context)
            .map_err(explain_limits)?;
        let label = format!("{} · {}", run.pack_name, run.label);
        let edits = decode(&run.invocations, base.source())?;
        if edits.is_empty() {
            self.message = Some(format!("{} made no changes.", run.label));
            return Ok(());
        }
        let count = edits.len();
        let proposal = base.propose(edits).map_err(|error| error.to_string())?;
        let receipt = self
            .document_mut()
            .session_mut()
            .apply_source_batch(&proposal)?;
        self.packs.record(PackApplication {
            pack: run.pack,
            command: id.to_owned(),
            source_sha256: run.source_sha256,
            level: run.level,
            document,
            receipt,
        });
        let edits = if count == 1 { "edit" } else { "edits" };
        self.message = Some(format!("{label}: {count} {edits}. Undo reverts them."));
        Ok(())
    }

    /// Reload every installed pack (`packs.reload-all`).
    pub(crate) fn reload_command_packs(&mut self) {
        self.message = Some(match self.packs.host() {
            Err(reason) => reason.to_owned(),
            Ok(host) => match host.reload_all().as_slice() {
                [] => "Command packs reloaded.".to_owned(),
                failures => failures.join("; "),
            },
        });
    }

    /// Install the pack at the panel's path, at `level`.
    pub(crate) fn install_command_pack(&mut self, level: Level) {
        let path = self.packs.install_path.text().trim().to_owned();
        if path.is_empty() {
            self.message = Some("Enter a pack folder to install.".into());
            return;
        }
        self.install_command_pack_from(Path::new(&path), level);
    }

    pub(crate) fn install_command_pack_from(&mut self, root: &Path, level: Level) {
        self.message = Some(match self.packs.host() {
            Err(reason) => reason.to_owned(),
            Ok(host) => match host.install(root, level) {
                Ok(id) => format!("Installed command pack {id} ({}).", level.label()),
                Err(error) => error,
            },
        });
    }

    pub(crate) fn pack_action(&mut self, id: &str, action: PackAction) {
        let Ok(host) = self.packs.host() else {
            return;
        };
        let result = match action {
            PackAction::Reload => host.reload(id).map(|()| format!("Reloaded {id}.")),
            PackAction::Unload => host.unload(id).map(|()| format!("Unloaded {id}.")),
            PackAction::Level(level) => host
                .set_level(id, level)
                .map(|()| format!("{id} now runs as {}.", level.label())),
        };
        self.message = Some(result.unwrap_or_else(|error| error));
    }
}

/// What a row's buttons ask of one installed pack.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PackAction {
    Reload,
    Unload,
    Level(Level),
}

#[cfg(test)]
mod tests;
