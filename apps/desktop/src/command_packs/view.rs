// Copyright 2026 Mark Alan Boykin
// SPDX-License-Identifier: MPL-2.0

//! The Command packs panel (macro packs MP2 step 8, D5): beside Appearance,
//! listing installed packs with their level, commands, grants and last failed
//! reload, the pack folders not yet installed, and recent applications and
//! refusals. It matches Turnstone's settings section (graphshell command
//! packs D17).

use cambium::{Keyed, TextInput, button, el, lens, span, text_field_typed};
use command_packs::{Level, PackHost, PackRow};

use super::PackAction;
use crate::workspace::{DesktopState, DesktopView};

fn line(text: String) -> DesktopView {
    Box::new(span(text).attr("class", "knot-pack-line"))
}

fn pack_button(label: &'static str, aria: String, id: String, action: PackAction) -> DesktopView {
    Box::new(
        button(label, move |state: &mut DesktopState, _| {
            state.pack_action(&id, action);
        })
        .attr("aria-label", aria),
    )
}

fn install_buttons(name: &str, root: std::path::PathBuf) -> DesktopView {
    let dev_root = root.clone();
    Box::new(el(
        "div",
        (
            button("Install", move |state: &mut DesktopState, _| {
                state.install_command_pack_from(&root, Level::Conformant);
            })
            .attr("aria-label", format!("Install {name}")),
            button("Install in dev mode", move |state: &mut DesktopState, _| {
                state.install_command_pack_from(&dev_root, Level::Dev);
            })
            .attr("aria-label", format!("Install {name} in dev mode")),
        ),
    ))
}

fn pack_row(row: &PackRow) -> (String, DesktopView) {
    let other = row.level.other();
    let mut parts: Vec<(&str, DesktopView)> = vec![
        (
            "name",
            line(format!(
                "{} ({}) \u{2014} {} \u{2014} {}",
                row.name,
                row.id,
                row.level.label(),
                row.status
            )),
        ),
        ("commands", line(format!("Commands: {}", row.commands.join("; ")))),
        ("grants", line(format!("Grants: {}", row.grants))),
    ];
    if let Some(failure) = &row.last_failure {
        parts.push(("failure", line(format!("Last failed reload: {failure}"))));
    }
    parts.push((
        "actions",
        Box::new(el(
            "div",
            (
                pack_button(
                    "Reload",
                    format!("Reload {}", row.id),
                    row.id.clone(),
                    PackAction::Reload,
                ),
                pack_button(
                    "Unload",
                    format!("Unload {}", row.id),
                    row.id.clone(),
                    PackAction::Unload,
                ),
                pack_button(
                    if other == Level::Dev {
                        "Use dev mode"
                    } else {
                        "Use conformant"
                    },
                    format!("Set {} admission level", row.id),
                    row.id.clone(),
                    PackAction::Level(other),
                ),
            ),
        )
        .attr("class", "knot-pack-actions")),
    ));
    (
        row.id.clone(),
        Box::new(
            el("div", Keyed::new(parts))
                .attr("class", "knot-pack-row")
                .attr("aria-label", format!("Command pack {}", row.id)),
        ) as DesktopView,
    )
}

fn history(state: &DesktopState, host: &PackHost) -> Vec<(String, DesktopView)> {
    let mut history: Vec<(String, DesktopView)> = state
        .packs
        .applications()
        .enumerate()
        .map(|(index, applied)| {
            (
                format!("applied-{index}"),
                line(format!(
                    "Applied {} to {}: {} edits, revision {} to {} ({}, script {})",
                    applied.command,
                    applied.document,
                    applied.receipt.ranges.len(),
                    applied.receipt.base.revision,
                    applied.receipt.result.revision,
                    applied.level.label(),
                    &applied.source_sha256[..applied.source_sha256.len().min(12)],
                )),
            )
        })
        .collect();
    history.extend(
        host.refusals()
            .into_iter()
            .enumerate()
            .map(|(index, refusal)| (format!("refused-{index}"), line(refusal))),
    );
    if history.is_empty() {
        history.push(("none".into(), line("No macro has run yet.".into())));
    }
    history
}

fn install_controls() -> DesktopView {
    Box::new(el(
        "div",
        (
            el(
                "label",
                (
                    "Pack folder",
                    lens(
                        |input: &mut TextInput| text_field_typed(input),
                        |state: &mut DesktopState| &mut state.packs.install_path,
                    ),
                ),
            )
            .attr("id", "knot-pack-path-field")
            .attr("class", "knot-path-field"),
            button("Install", |state: &mut DesktopState, _| {
                state.install_command_pack(Level::Conformant);
            })
            .attr("id", "knot-pack-install"),
            button("Install in dev mode", |state: &mut DesktopState, _| {
                state.install_command_pack(Level::Dev);
            })
            .attr("id", "knot-pack-install-dev"),
            span(
                "A pack granted an effect class may also run commands Knot later adds to that class.",
            )
            .attr("class", "knot-pack-line"),
        ),
    ))
}

pub(crate) fn panel(state: &DesktopState) -> DesktopView {
    let host = match state.packs.host() {
        Ok(host) => host,
        Err(reason) => {
            return Box::new(
                el("section", (el("h3", "Command packs"), line(reason.to_owned())))
                    .attr("class", "knot-appearance-panel knot-command-packs")
                    .attr("id", "knot-command-packs-panel")
                    .attr("aria-label", "Command packs"),
            );
        },
    };
    let listing = host.listing();
    let rows = listing
        .rows
        .iter()
        .map(pack_row)
        .collect::<Vec<_>>();
    let available = listing
        .available
        .iter()
        .map(|root| {
            let name = root
                .file_name()
                .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
            (
                name.clone(),
                Box::new(el(
                    "div",
                    (
                        line(format!("Not installed: {name}")),
                        install_buttons(&name, root.clone()),
                    ),
                )) as DesktopView,
            )
        })
        .collect::<Vec<_>>();
    let history = history(state, host);
    let install = install_controls();
    Box::new(
        el(
            "section",
            (
                el("h3", "Command packs"),
                install,
                el("div", Keyed::new(rows)),
                el("div", Keyed::new(available)),
                el("h4", "History"),
                el("div", Keyed::new(history)).attr("aria-label", "Command pack history"),
            ),
        )
        .attr("class", "knot-appearance-panel knot-command-packs")
        .attr("id", "knot-command-packs-panel")
        .attr("aria-label", "Command packs"),
    )
}
