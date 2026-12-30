use cambium::{Keyed, TextInput, button, el, lens, span, text_field_typed};
use command_packs::{HeldPack, Level, PackHost, PackRow, RunRecord, UpdatePolicy};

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

/// What the pack's update is, and the buttons to take it or undo the last one.
fn update_parts(row: &PackRow) -> Vec<(&'static str, DesktopView)> {
    let id = &row.id;
    let mut parts = Vec::new();
    let signed = match &row.release {
        Some(release) => format!("Version {}, signed by {}", release.version, release.author),
        None => "Unsigned: changes to it always ask".into(),
    };
    parts.push(("signed", line(signed)));
    if let Some(update) = &row.update {
        let version = &update.release.version;
        parts.push(("waiting", line(format!("Version {version} is waiting: {}", update.why))));
        let aria = format!("Update {id} to {version}");
        parts.push(("update", pack_button("Update", aria, id.clone(), PackAction::Update)));
    }
    if let Some(previous) = &row.previous {
        let aria = format!("Take {id} back to {previous}");
        parts.push(("back", pack_button("Go back", aria, id.clone(), PackAction::GoBack)));
    }
    parts
}

fn policy_row(current: UpdatePolicy) -> DesktopView {
    let now = format!("Signed updates that ask for nothing new: {}", current.label());
    let mut parts: Vec<(&str, DesktopView)> = vec![("now", line(now))];
    for policy in UpdatePolicy::ALL {
        if policy != current {
            let label = policy.label();
            parts.push((
                label,
                Box::new(
                    button(label, move |state: &mut DesktopState, _| {
                        state.change_packs(|host| host.set_update_policy(policy));
                    })
                    .attr("aria-label", format!("Set updates to {label}")),
                ),
            ));
        }
    }
    parts.push((
        "check",
        Box::new(
            button("Check now", |state: &mut DesktopState, _| {
                state.change_packs(|host| {
                    host.check_updates();
                    Ok(())
                });
            })
            .attr("aria-label", "Check command packs for updates"),
        ),
    ));
    Box::new(el("div", Keyed::new(parts)).attr("class", "knot-pack-row"))
}

fn pack_row(row: &PackRow) -> (String, DesktopView) {
    let other = row.level.other();
    let pause = if row.paused { "Resume" } else { "Pause" };
    let mut parts: Vec<(&str, DesktopView)> = vec![
        (
            "name",
            line(format!(
                "{} ({}) \u{2014} {} \u{2014} {}",
                row.name,
                row.id,
                row.level.label(),
                if row.paused { "Paused" } else { row.status.as_str() }
            )),
        ),
        ("commands", line(format!("Commands: {}", row.commands.join("; ")))),
        ("grants", line(format!("Grants: {}", row.grants))),
        ("digest", line(format!("Checksum: {}", row.digest))),
    ];
    parts.extend(update_parts(row));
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
                    pause,
                    format!("{pause} {}", row.id),
                    row.id.clone(),
                    PackAction::Pause(!row.paused),
                ),
                pack_button(
                    "Remove",
                    format!("Remove {}", row.id),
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

fn applied_line(applied: &RunRecord) -> String {
    let receipt = applied.receipt.as_ref();
    let revision = |side: &str| {
        receipt
            .and_then(|receipt| receipt[side]["revision"].as_u64())
            .map_or_else(|| "?".into(), |revision| revision.to_string())
    };
    format!(
        "Applied {} to {}: {} edits, revision {} to {} ({}, pack {})",
        applied.command,
        applied.target.as_deref().unwrap_or("a document"),
        receipt
            .and_then(|receipt| receipt["ranges"].as_array())
            .map_or(0, Vec::len),
        revision("base"),
        revision("result"),
        applied.level.map_or("unknown level", Level::label),
        applied.digest,
    )
}

/// A pack that did not load: its files changed, or they cannot be read.
fn held_row(pack: &HeldPack) -> (String, DesktopView) {
    let name = pack
        .root
        .file_name()
        .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
    let (admit, forget, level) = (pack.root.clone(), pack.root.clone(), pack.level);
    (
        pack.root.to_string_lossy().into_owned(),
        Box::new(
            el(
                "div",
                (
                    line(format!("Not loaded: {name} \u{2014} {}", pack.why)),
                    button("Admit again", move |state: &mut DesktopState, _| {
                        state.install_command_pack_from(&admit, level);
                    })
                    .attr("aria-label", format!("Admit {name} again")),
                    button("Forget", move |state: &mut DesktopState, _| {
                        if let Ok(host) = state.packs.host() {
                            host.forget_held(&forget);
                        }
                    })
                    .attr("aria-label", format!("Forget {name}")),
                ),
            )
            .attr("class", "knot-pack-row"),
        ),
    )
}

fn history(state: &DesktopState, host: &PackHost) -> Vec<(String, DesktopView)> {
    let mut history: Vec<(String, DesktopView)> = state
        .packs
        .applications()
        .into_iter()
        .enumerate()
        .map(|(index, applied)| {
            (
                format!("applied-{index}"),
                line(applied_line(&applied)),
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
    let held = listing.held.iter().map(held_row).collect::<Vec<_>>();
    let history = history(state, host);
    let install = install_controls();
    Box::new(
        el(
            "section",
            (
                crate::authoring::desktop::panel(state),
                el("h3", "Command packs"),
                install,
                policy_row(listing.policy),
                el("div", Keyed::new(rows)),
                el("div", Keyed::new(held)),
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
