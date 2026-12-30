//! Local installations are immutable copies. Trust refers to bytes, the
//! named operation and scope, never the display name or original path.
use super::commands::{APPLY, Comparison, Tool};
use super::{Budget, Host, Limits, Scope};
use crate::workspace::{DesktopState, DesktopView};
use cambium::{Keyed, TextInput, button, el, lens, span, text_field_typed};
use knot_document::authoring::Outcome;
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::Read,
    path::{Path, PathBuf},
};

#[cfg(test)]
mod tests;
mod view;
pub(crate) use view::panel;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct Install {
    name: String,
    digest: String,
    revision: u64,
    #[serde(default)]
    immediate: Vec<(String, Access)>,
}

#[derive(Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Debug)]
enum Access {
    Selection,
    Document,
}

impl Install {
    fn allows(&self, scope: Access) -> bool {
        self.immediate
            .iter()
            .any(|(c, a)| c == APPLY.id && *a == scope)
    }

    fn path(&self, root: &Path) -> Result<PathBuf, String> {
        let hex = self
            .digest
            .strip_prefix("sha256:")
            .filter(|s| s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit()))
            .ok_or("Invalid installed component digest")?;
        Ok(root.join(format!("{hex}.wasm")))
    }

    fn read(&self, root: &Path) -> Result<Vec<u8>, String> {
        let bytes = read_component(&self.path(root)?)?;
        if digest(&bytes) != self.digest {
            return Err("Component changed. Install it again.".into());
        }
        Ok(bytes)
    }
}

fn digest(bytes: &[u8]) -> String {
    proofs::Hash::sha256(bytes).to_oci()
}

fn read_component(path: &Path) -> Result<Vec<u8>, String> {
    let file = fs::File::open(path).map_err(error)?;
    if !file.metadata().map_err(error)?.is_file() {
        return Err("Choose a component file.".into());
    }
    let limit = Budget::pure().transfer_bytes;
    let mut bytes = Vec::new();
    file.take(limit as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(error)?;
    if bytes.len() > limit || !bytes.starts_with(b"\0asm\x0d\0\x01\0") {
        return Err("Expected a WebAssembly component within the transfer limit.".into());
    }
    Ok(bytes)
}

/// Reject other worlds before granting any text. Wasmtime also checks
/// the complete function type when linking the stored artifact.
fn admit_text(bytes: &[u8]) -> Result<(), String> {
    use wasmparser::{ComponentExternalKind, Parser, Payload, Validator};
    Validator::new().validate_all(bytes).map_err(error)?;
    let mut depth = 0usize;
    for payload in Parser::new(0).parse_all(bytes) {
        match payload.map_err(error)? {
            Payload::ComponentSection { .. } | Payload::ModuleSection { .. } => depth += 1,
            Payload::End(_) => depth = depth.saturating_sub(1),
            Payload::ComponentExportSection(exports) if depth == 0 => {
                for export in exports {
                    let export = export.map_err(error)?;
                    if export.name.name == "mere:authoring/text@0.1.0"
                        && export.kind == ComponentExternalKind::Instance
                    {
                        return Ok(());
                    }
                }
            },
            _ => (),
        }
    }
    Err("This component does not export mere:authoring/text@0.1.0.".into())
}

fn error(e: impl std::fmt::Display) -> String {
    e.to_string()
}
fn refusal(e: impl std::fmt::Debug) -> String {
    format!("Editing command refused: {e:?}")
}

struct Review {
    tool: Install,
    scope: Access,
    original: Comparison,
    refreshed: Option<Comparison>,
}

#[derive(Default)]
pub(crate) struct Editing {
    root: Option<PathBuf>,
    pub(super) path: TextInput,
    installs: Vec<Install>,
    pending: Option<Review>,
    error: Option<String>,
    #[cfg(feature = "mere-retention")]
    pub(crate) passages: super::passages::Passages,
}

impl Editing {
    pub(crate) fn open(root: Option<&Path>) -> Self {
        let Some(root) = root else {
            return Self::default();
        };
        let mut state = Self {
            root: Some(root.join("editing-tools")),
            #[cfg(feature = "mere-retention")]
            passages: super::passages::Passages::open(root),
            ..Self::default()
        };
        match state.list() {
            Ok(rows) => state.installs = rows,
            Err(reason) => state.error = Some(reason),
        }
        state
    }

    fn root(&self) -> Result<&Path, String> {
        self.root
            .as_deref()
            .ok_or_else(|| "Local tool storage unavailable".into())
    }

    fn list(&self) -> Result<Vec<Install>, String> {
        match fs::read(self.root()?.join("tools-v1.json")) {
            Ok(raw) => serde_json::from_slice(&raw).map_err(error),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
            Err(e) => Err(error(e)),
        }
    }

    fn save(&mut self, rows: Vec<Install>) -> Result<(), String> {
        let path = self.root()?.join("tools-v1.json");
        if self.list()? != self.installs {
            return Err("The tool list changed in another window. Reopen it first.".into());
        }
        let mut tmp = tempfile::NamedTempFile::new_in(self.root()?).map_err(error)?;
        serde_json::to_writer(&mut tmp, &rows).map_err(error)?;
        tmp.as_file().sync_all().map_err(error)?;
        tmp.persist(path).map_err(error)?;
        self.pending = None;
        self.installs = rows;
        Ok(())
    }

    pub(crate) fn install(&mut self, path: &Path) -> Result<String, String> {
        let bytes = read_component(path)?;
        admit_text(&bytes)?;
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .ok_or("Missing tool name")?
            .to_owned();
        let digest = digest(&bytes);
        let row = Install {
            name: name.clone(),
            digest,
            revision: (uuid::Uuid::new_v4().as_u128() as u64).max(1),
            immediate: Vec::new(),
        };
        fs::create_dir_all(self.root()?).map_err(error)?;
        let path = row.path(self.root()?)?;
        if !path.exists() {
            use std::io::Write;
            let mut file = tempfile::NamedTempFile::new_in(self.root()?).map_err(error)?;
            file.write_all(&bytes).map_err(error)?;
            file.persist_noclobber(path).map_err(error)?;
        }
        row.read(self.root()?)?;
        let mut rows = self.installs.clone();
        rows.retain(|i| i.name != name && i.digest != row.digest);
        rows.push(row);
        self.save(rows)?;
        Ok(format!(
            "{name} installed. Review is required for both scopes."
        ))
    }

    fn change(&mut self, tool: &Install, toggle: Option<Access>) -> Result<String, String> {
        let mut rows = self.installs.clone();
        let i = rows.iter().position(|r| r == tool).ok_or("Tool changed")?;
        let message = if let Some(scope) = toggle {
            let row = &mut rows[i];
            if row.allows(scope) {
                row.immediate.retain(|(c, a)| c != APPLY.id || *a != scope);
                "Review required."
            } else {
                row.read(self.root()?)?;
                row.immediate.push((APPLY.id.into(), scope));
                "Immediate application granted for this version and scope."
            }
        } else {
            rows.remove(i);
            "Tool removed."
        };
        self.save(rows)?;
        Ok(message.into())
    }

    fn authorized(&self, tool: &Install) -> Result<Vec<u8>, String> {
        if !self.list()?.contains(tool) {
            return Err("The tool or its permissions changed.".into());
        }
        tool.read(self.root()?)
    }
}

impl DesktopState {
    fn propose_tool(&mut self, install: &Install, access: Access) -> Result<String, String> {
        if self.editing.pending.is_some() {
            return Err("Apply or cancel the open comparison first.".into());
        }
        if let Some(reason) = self.pack_target_unavailable() {
            return Err(reason.into());
        }
        let bytes = self.editing.authorized(install)?;
        let scope = match access {
            Access::Selection => {
                let input = self.document().session().input();
                if !input.has_selection() {
                    return Err("Select text first.".into());
                }
                Scope::Selection(input.caret_selection())
            },
            Access::Document => Scope::WholeDocument,
        };
        let sandbox = Budget::pure();
        let generation = install.revision;
        let offer = self
            .offer_text_review(Tool {
                component: &bytes,
                scope,
                sandbox,
                limits: Limits {
                    windows: 1,
                    read_bytes: sandbox.transfer_bytes,
                    operations: 65536,
                    write_bytes: sandbox.transfer_bytes,
                },
                revision: install.revision,
                generation,
            })
            .map_err(refusal)?;
        let invocation = offer.invocation().clone();
        let review = offer
            .run(
                &invocation,
                generation,
                &Host::new().map_err(error)?,
                self.document(),
                |digest, _, _| digest == install.digest && self.editing.authorized(install).is_ok(),
            )
            .map_err(refusal)?
            .result?;
        let Some(original) = review else {
            return Ok("No changes proposed.".into());
        };
        self.editing.pending = Some(Review {
            tool: install.clone(),
            scope: access,
            original,
            refreshed: None,
        });
        if install.allows(access) {
            self.finish_tool(true)
        } else {
            Ok("Compare the proposed edit before applying.".into())
        }
    }

    fn refresh_tool(&mut self) -> Result<String, String> {
        let pending = self.editing.pending.as_ref().ok_or("Missing comparison")?;
        self.editing.authorized(&pending.tool)?;
        let current = self.document();
        let base = pending.original.review().request().operations.base();
        if current.session().source_stamp() == *base {
            return Err("The proposal is already current.".into());
        }
        let refreshed = pending.original.refresh(current.changes_since(base), current)
            .map_err(|_| "Cannot prove the selected edits are untouched. The original remains available.")?;
        self.editing.pending.as_mut().unwrap().refreshed = Some(refreshed);
        Ok("Refreshed against the open document. Review the new comparison.".into())
    }

    fn finish_tool(&mut self, apply: bool) -> Result<String, String> {
        let review = self.editing.pending.as_ref().ok_or("Missing comparison")?;
        if apply {
            if let Some(reason) = self.pack_target_unavailable() {
                return Err(reason.into());
            }
            self.editing.authorized(&review.tool)?;
            let preview = review.refreshed.as_ref().unwrap_or(&review.original);
            if preview.review().request().operations.base()
                != &self.document().session().source_stamp()
            {
                return Err("Document changed. Refresh the comparison or cancel.".into());
            }
        }
        let Review {
            tool,
            original,
            refreshed,
            ..
        } = self.editing.pending.take().unwrap();
        let generation = tool.revision;
        let comparison = refreshed.unwrap_or(original);
        let id = comparison.review().request().request_id.clone();
        let offer = comparison.offer_apply(generation).map_err(refusal)?;
        let invocation = offer.invocation().clone();
        if !apply {
            offer.cancel(&invocation, generation).map_err(refusal)?;
            return Ok("Comparison cancelled.".into());
        }
        let allowed = self.editing.authorized(&tool).is_ok();
        let result = self
            .apply_text_review(offer, &invocation, generation, |r| {
                allowed && r.request_id == id && r.author == tool.digest
            })
            .map_err(refusal)?
            .result;
        match result {
            Outcome::Applied(_) => Ok("Applied to the draft. Undo reverts it.".into()),
            Outcome::Refused(e) => Err(e),
            Outcome::Stale => Err("The source changed.".into()),
            _ => Err("The owner did not confirm application.".into()),
        }
    }
}
