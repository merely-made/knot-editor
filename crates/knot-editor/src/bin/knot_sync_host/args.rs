// Copyright 2026 Mark Alan Boykin
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
// SPDX-License-Identifier: MPL-2.0

//! The sync host's command line.

use std::path::PathBuf;

#[cfg_attr(test, derive(Debug))]
pub(crate) struct Args {
    pub(crate) data_root: PathBuf,
    pub(crate) persona: personae::PersonaId,
    pub(crate) label: String,
    pub(crate) log_file: Option<PathBuf>,
    pub(crate) pair: Option<String>,
    pub(crate) unpair: Option<String>,
    pub(crate) pairing_facts: bool,
    /// Keep evidence in the resident's custody through its blob door instead
    /// of a store in this process (cycle breaks P2 step 3).
    pub(crate) door_custody: bool,
    pub(crate) max_artifact_bytes: u64,
    /// Write this host's bootstrap ticket here once it listens, for a peer
    /// that cannot discover it (tests, receipts).
    pub(crate) ticket_file: Option<PathBuf>,
    /// The route the supervised host offers Knot's projection on, through the
    /// door's projection-provider route (cycle breaks P2 remainder, ruling 2).
    /// `None` offers nothing. Only meaningful with `--door-custody`.
    pub(crate) offer_route: Option<String>,
}

/// The route Knot's editor lane has always been served on.
const DEFAULT_OFFER_ROUTE: &str = "knot";

pub(crate) fn parse_args() -> Result<Args, String> {
    parse_from(std::env::args().skip(1).collect())
}

fn parse_from(args: Vec<String>) -> Result<Args, String> {
    // Up to two leading positionals: a data root, a persona UUID, or both in
    // that order. A UUID cannot be mistaken for a path in practice, so one
    // positional is read as whichever it parses as. Omitted, the family
    // answers: the shared root, and the sole persona wallet under it.
    let positional: Vec<&String> = args
        .iter()
        .take_while(|arg| !arg.starts_with("--"))
        .collect();
    let parse_persona = |value: &str| {
        value
            .parse::<uuid::Uuid>()
            .map(personae::PersonaId::from_uuid)
            .map_err(|error| format!("persona must be a UUID: {error}"))
    };
    let (data_root, persona) = match positional.as_slice() {
        [] => (None, None),
        [one] => match one.parse::<uuid::Uuid>() {
            Ok(uuid) => (None, Some(personae::PersonaId::from_uuid(uuid))),
            Err(_) => (Some(PathBuf::from(one.as_str())), None),
        },
        [root, persona] => (
            Some(PathBuf::from(root.as_str())),
            Some(parse_persona(persona)?),
        ),
        _ => return Err(usage()),
    };
    let data_root = data_root.unwrap_or_else(pandect::shared_root::shared_root);
    let persona = match persona {
        Some(persona) => persona,
        // Resolving rather than guessing: personas are real cryptographic
        // identities, and syncing the wrong one is not a recoverable oops.
        None => {
            let personas = sporran::wallet_store::list_personas(&data_root).map_err(|error| {
                format!(
                    "could not list personas under {}: {error}",
                    data_root.display()
                )
            })?;
            match personas.as_slice() {
                [only] => *only,
                [] => {
                    return Err(format!(
                        "no persona wallet exists under {} yet; pair this device first, or \
                         name a persona explicitly\n{}",
                        data_root.display(),
                        usage()
                    ));
                }
                several => {
                    return Err(format!(
                        "several personas live under {}; name one of: {}\n{}",
                        data_root.display(),
                        several
                            .iter()
                            .map(|persona| persona.as_uuid().to_string())
                            .collect::<Vec<_>>()
                            .join(", "),
                        usage()
                    ));
                }
            }
        }
    };
    let mut argv = args.iter().skip(positional.len()).cloned();
    let mut label = "knot".to_string();
    let mut log_file = None;
    let mut pair = None;
    let mut unpair = None;
    let mut pairing_facts = false;
    let mut door_custody = false;
    let mut ticket_file = None;
    let mut max_artifact_bytes = 64 * 1024 * 1024u64;
    let mut offer_route = Some(DEFAULT_OFFER_ROUTE.to_string());
    while let Some(arg) = argv.next() {
        match arg.as_str() {
            "--label" => label = argv.next().ok_or("--label needs a value")?,
            "--log-file" => {
                log_file = Some(PathBuf::from(
                    argv.next().ok_or("--log-file needs a value")?,
                ))
            }
            "--pair-writer" => pair = Some(argv.next().ok_or("--pair-writer needs a value")?),
            "--unpair-writer" => unpair = Some(argv.next().ok_or("--unpair-writer needs a value")?),
            "--pairing-facts" => pairing_facts = true,
            "--door-custody" => door_custody = true,
            "--offer-route" => offer_route = Some(argv.next().ok_or("--offer-route needs a value")?),
            "--no-offer" => offer_route = None,
            "--ticket-file" => {
                ticket_file = Some(PathBuf::from(
                    argv.next().ok_or("--ticket-file needs a value")?,
                ))
            }
            // The per-lane store the resident's custody replaced (B-K1).
            "--evidence-root" => {
                let root = argv.next().ok_or("--evidence-root needs a value")?;
                return Err(knot_editor::old_form::refusal(
                    PathBuf::from(root).display(),
                    "a Knot evidence store kept outside the resident's custody",
                ));
            }
            "--max-artifact-bytes" => {
                max_artifact_bytes = argv
                    .next()
                    .ok_or("--max-artifact-bytes needs a value")?
                    .parse()
                    .map_err(|error| format!("--max-artifact-bytes: {error}"))?
            }
            other => return Err(format!("unknown argument: {other}")),
        }
    }
    Ok(Args {
        data_root,
        persona,
        label,
        log_file,
        pair,
        unpair,
        pairing_facts,
        door_custody,
        max_artifact_bytes,
        ticket_file,
        offer_route,
    })
}

pub(crate) fn usage() -> String {
    "usage: knot_sync_host [<data-root>] [<persona-uuid>] [--label <name>] \
     [--log-file <path>] [--door-custody \
     [--max-artifact-bytes <n>] [--offer-route <route> | --no-offer]] \
     [--ticket-file <path>]\n\
     omitted, the family answers: the shared root (MERE_ROOT or the platform \
     data dir), and the sole persona wallet under it\n\
     pair and exit: --pair-writer <64-hex> | --unpair-writer <64-hex>\n\
     what the others need: --pairing-facts"
        .to_string()
}
#[cfg(test)]
mod tests {
    use super::*;
    use sporran::wallet_store::{
        KeyEpochId, PersonaChainRoot, PersonaWalletManifest, save_persona_wallet,
    };

    fn scratch(tag: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("knot-sync-host-args-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn seed_wallet(root: &std::path::Path, uuid: u128) -> personae::PersonaId {
        let persona = personae::PersonaId::from_uuid(uuid::Uuid::from_u128(uuid));
        save_persona_wallet(
            root,
            &PersonaWalletManifest::new(
                persona,
                PersonaChainRoot([7u8; 32]),
                KeyEpochId(uuid::Uuid::from_u128(0x9999)),
            ),
        )
        .unwrap();
        persona
    }

    fn args(parts: &[&str]) -> Vec<String> {
        parts.iter().map(|part| part.to_string()).collect()
    }

    #[test]
    fn a_root_alone_resolves_its_sole_persona() {
        // The ordinary machine: nobody should have to hand-copy a UUID to
        // sync the only persona they have.
        let root = scratch("sole");
        let persona = seed_wallet(&root, 0x42);
        let parsed = parse_from(args(&[root.to_str().unwrap(), "--label", "study"])).unwrap();
        assert_eq!(parsed.persona, persona);
        assert_eq!(parsed.data_root, root);
        assert_eq!(parsed.label, "study", "flags still parse after resolution");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_lone_uuid_reads_as_a_persona_not_a_path() {
        let parsed = parse_from(args(&["00000000-0000-0000-0000-000000000042"])).unwrap();
        assert_eq!(
            parsed.persona,
            personae::PersonaId::from_uuid(uuid::Uuid::from_u128(0x42))
        );
    }

    #[test]
    fn both_positionals_still_work_exactly_as_before() {
        let root = scratch("explicit");
        let parsed = parse_from(args(&[
            root.to_str().unwrap(),
            "00000000-0000-0000-0000-000000000011",
        ]))
        .unwrap();
        assert_eq!(parsed.data_root, root);
        assert_eq!(
            parsed.persona,
            personae::PersonaId::from_uuid(uuid::Uuid::from_u128(0x11))
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn zero_and_several_personas_are_told_not_guessed() {
        let empty = scratch("zero");
        let error = parse_from(args(&[empty.to_str().unwrap()])).unwrap_err();
        assert!(error.contains("no persona wallet exists"), "{error}");

        let crowded = scratch("several");
        let a = seed_wallet(&crowded, 0x21);
        let b = seed_wallet(&crowded, 0x22);
        let error = parse_from(args(&[crowded.to_str().unwrap()])).unwrap_err();
        assert!(error.contains(&a.as_uuid().to_string()), "{error}");
        assert!(
            error.contains(&b.as_uuid().to_string()),
            "names what exists so the fix is a copy, not a hunt: {error}"
        );
        let _ = std::fs::remove_dir_all(&empty);
        let _ = std::fs::remove_dir_all(&crowded);
    }

    #[test]
    fn an_old_evidence_store_is_refused_by_name() {
        let error = parse_from(args(&[
            "00000000-0000-0000-0000-000000000042",
            "--door-custody",
            "--evidence-root",
            "old-evidence",
        ]))
        .unwrap_err();
        assert!(
            error.starts_with("old-evidence is in an old form this build does not read"),
            "{error}"
        );
        assert!(error.contains("outside the resident's custody"), "{error}");
    }
}
