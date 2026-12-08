// Copyright 2026 Mark Alan Boykin
// SPDX-License-Identifier: MPL-2.0

//! Scenario verbs for the macro-pack receipt (macro packs MP3):
//!
//! - `pack-install <pack folder> [dev]` copies the folder into the capture
//!   directory's `packs/` and installs that scratch copy, so the receipt can
//!   edit it without touching the checked-in fixture. A relative folder is
//!   resolved against `$KNOT_SRC` (the repository root) when it is set, since a
//!   LaunchServices launch starts in `/`.
//! - `pack-replace <pack> <file> <from> <to>` replaces text in a scratch copy.
//! - `disk-baseline` records the focused document's file bytes and buffer;
//!   `assert-disk-unchanged` fails if the file differs (a macro never saves),
//!   `assert-source-baseline` if the buffer is not byte-identical to it.
//! - `assert-source-contains <text>` checks the focused buffer.

use std::path::{Path, PathBuf};

use command_packs::Level;

use super::KnotLane;

impl KnotLane {
    fn scratch_root(&self) -> Result<PathBuf, String> {
        if let Some((scratch, _)) = &self.pack_dirs {
            return Ok(scratch.clone());
        }
        std::env::var_os("KNOT_CAPTURE_DIR")
            .map(|dir| PathBuf::from(dir).join("packs"))
            .ok_or_else(|| "No capture directory".into())
    }

    fn pack_folder(&self, folder: &str) -> PathBuf {
        match &self.pack_dirs {
            Some((_, base)) => base.join(folder),
            None => std::env::var_os("KNOT_SRC")
                .map_or_else(|| PathBuf::from(folder), |root| PathBuf::from(root).join(folder)),
        }
    }
}

fn copy_pack(from: &Path, to: &Path) -> Result<(), String> {
    std::fs::create_dir_all(to).map_err(|e| e.to_string())?;
    for entry in std::fs::read_dir(from).map_err(|e| format!("{}: {e}", from.display()))? {
        let entry = entry.map_err(|e| e.to_string())?;
        std::fs::copy(entry.path(), to.join(entry.file_name())).map_err(|e| e.to_string())?;
    }
    Ok(())
}

fn focused_file(ctx: &mandrake::Ctx<'_, KnotLane>) -> Result<PathBuf, String> {
    ctx.runner
        .state()
        .document()
        .session()
        .source_path()
        .map(Path::to_path_buf)
        .ok_or_else(|| "The focused document has no file".into())
}

impl KnotLane {
    /// Run a macro-pack verb; `None` when `parts` names none.
    pub(super) fn pack_step(
        &mut self,
        ctx: &mut mandrake::Ctx<'_, Self>,
        parts: &[&str],
    ) -> Option<Result<(), String>> {
        Some(match parts {
            ["pack-install", folder, rest @ ..] => (|| {
                let level = match rest {
                    [] => Level::Conformant,
                    ["dev"] => Level::Dev,
                    _ => return Err("pack-install <folder> [dev]".to_owned()),
                };
                let from = self.pack_folder(folder);
                let name = from.file_name().ok_or("pack folder has no name")?;
                let to = self.scratch_root()?.join(name);
                copy_pack(&from, &to)?;
                ctx.runner
                    .update(|state| state.install_command_pack_from(&to, level));
                let message = ctx.runner.state().message.clone().unwrap_or_default();
                message
                    .starts_with("Installed")
                    .then_some(())
                    .ok_or(message)
            })(),
            ["pack-replace", pack, file, from, to] => (|| {
                let path = self.scratch_root()?.join(pack).join(file);
                let text = std::fs::read_to_string(&path).map_err(|e| e.to_string())?;
                if !text.contains(from) {
                    return Err(format!("{file} does not contain {from}"));
                }
                std::fs::write(&path, text.replace(from, to)).map_err(|e| e.to_string())
            })(),
            ["disk-baseline"] => (|| {
                let path = focused_file(ctx)?;
                let bytes = std::fs::read(&path).map_err(|e| e.to_string())?;
                let source = ctx.runner.state().document().session().input().text();
                self.source_baseline = Some(source.to_owned());
                self.disk_baseline = Some((path, bytes));
                Ok(())
            })(),
            ["assert-source-baseline"] => {
                let source = ctx.runner.state().document().session().input().text();
                match &self.source_baseline {
                    None => Err("No disk-baseline was recorded".to_owned()),
                    Some(baseline) if baseline == source => Ok(()),
                    Some(_) => Err("The source differs from its baseline".to_owned()),
                }
            },
            ["assert-source-contains", words @ ..] if !words.is_empty() => {
                let needle = words.join(" ");
                let source = ctx.runner.state().document().session().input().text();
                source
                    .contains(&needle)
                    .then_some(())
                    .ok_or_else(|| format!("The source does not contain {needle}"))
            },
            ["assert-disk-unchanged"] => (|| {
                let (path, bytes) = self
                    .disk_baseline
                    .as_ref()
                    .ok_or("No disk-baseline was recorded")?;
                let now = std::fs::read(path).map_err(|e| e.to_string())?;
                (&now == bytes)
                    .then_some(())
                    .ok_or_else(|| format!("{} changed on disk", path.display()))
            })(),
            _ => return None,
        })
    }
}
