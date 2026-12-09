// Copyright 2026 Mark Alan Boykin
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.
// SPDX-License-Identifier: MPL-2.0

//! The sync host's command line.

use std::path::PathBuf;

/// One pairing change: a carrier to dial or an earlier writer to admit
/// (D88, D89), added or removed.
#[cfg_attr(test, derive(Debug, PartialEq, Eq))]
pub(crate) struct Pairing {
    pub(crate) key: String,
    pub(crate) carrier: bool,
    pub(crate) add: bool,
}

#[cfg_attr(test, derive(Debug))]
pub(crate) struct Args {
    pub(crate) data_root: PathBuf,
    pub(crate) persona: personae::PersonaId,
    pub(crate) label: String,
    pub(crate) log_file: Option<PathBuf>,
    /// Pairing changes, in order, applied in one settings write.
    pub(crate) pairings: Vec<Pairing>,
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

/// Whether `args` names no persona, so custody's open profile answers.
pub(crate) fn names_no_persona(args: &[String]) -> bool {
    let mut positional = args.iter().take_while(|arg| !arg.starts_with("--"));
    match (positional.next(), positional.next()) {
        (None, _) => true,
        (Some(one), None) => one.parse::<uuid::Uuid>().is_err(),
        _ => false,
    }
}

/// `open_profile` is the persona of the profile custody has open, asked for
/// only when [`names_no_persona`].
pub(crate) fn parse_from(
    args: Vec<String>,
    open_profile: Option<Result<personae::PersonaId, String>>,
) -> Result<Args, String> {
    // Up to two leading positionals: a data root, a persona UUID, or both in
    // that order. A UUID cannot be mistaken for a path in practice, so one
    // positional is read as whichever it parses as. Omitted, the family
    // answers: the shared root, and the persona of custody's open profile.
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
        // Custody answers, never a guess among wallet files: a persona is
        // its profile's master key (persona document D23, D32).
        None => open_profile
            .unwrap_or_else(|| Err("no persona is named".into()))
            .map_err(|error| format!("{error}\n{}", usage()))?,
    };
    let mut argv = args.iter().skip(positional.len()).cloned();
    let mut label = "knot".to_string();
    let mut log_file = None;
    let mut pairings = Vec::new();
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
            flag @ ("--pair-carrier" | "--unpair-carrier" | "--pair-writer" | "--unpair-writer") => {
                pairings.push(Pairing {
                    key: argv.next().ok_or(format!("{flag} needs a value"))?,
                    carrier: flag.ends_with("carrier"),
                    add: flag.starts_with("--pair"),
                })
            }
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
        pairings,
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
     data dir), and the persona of the profile djinn has open\n\
     pair and exit, each repeatable: --pair-carrier <64-hex> | --unpair-carrier <64-hex> \
     | --pair-writer <64-hex> | --unpair-writer <64-hex>\n\
     what the others need: --pairing-facts"
        .to_string()
}
#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(tag: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("knot-sync-host-args-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn args(parts: &[&str]) -> Vec<String> {
        parts.iter().map(|part| part.to_string()).collect()
    }

    #[test]
    fn a_root_alone_takes_custodys_open_persona() {
        // The ordinary machine: nobody should have to hand-copy a UUID to
        // sync the persona they have open.
        let root = scratch("sole");
        let persona = personae::PersonaId::for_master(&[7u8; 32]);
        let named = args(&[root.to_str().unwrap(), "--label", "study"]);
        assert!(names_no_persona(&named));
        let parsed = parse_from(named, Some(Ok(persona))).unwrap();
        assert_eq!(parsed.persona, persona);
        assert_eq!(parsed.data_root, root);
        assert_eq!(parsed.label, "study", "flags still parse after resolution");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_lone_uuid_reads_as_a_persona_not_a_path() {
        let named = args(&["00000000-0000-0000-0000-000000000042"]);
        assert!(!names_no_persona(&named), "custody is not asked");
        let parsed = parse_from(named, None).unwrap();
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
        ]), None)
        .unwrap();
        assert_eq!(parsed.data_root, root);
        assert_eq!(
            parsed.persona,
            personae::PersonaId::from_uuid(uuid::Uuid::from_u128(0x11))
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn an_unanswered_persona_is_told_not_guessed() {
        let root = scratch("locked");
        let locked = Some(Err("djinn's vault is locked".to_string()));
        let error = parse_from(args(&[root.to_str().unwrap()]), locked).unwrap_err();
        assert!(error.contains("djinn's vault is locked"), "{error}");
        assert!(error.contains("usage:"), "says how to name one: {error}");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn pairing_flags_repeat_and_keep_their_order() {
        let parsed = parse_from(args(&[
            "00000000-0000-0000-0000-000000000042",
            "--pair-carrier",
            "c1",
            "--pair-writer",
            "w1",
            "--unpair-writer",
            "w0",
        ]), None)
        .unwrap();
        let change = |key: &str, carrier, add| Pairing { key: key.into(), carrier, add };
        assert_eq!(
            parsed.pairings,
            vec![change("c1", true, true), change("w1", false, true), change("w0", false, false)]
        );
    }

    #[test]
    fn an_old_evidence_store_is_refused_by_name() {
        let error = parse_from(args(&[
            "00000000-0000-0000-0000-000000000042",
            "--door-custody",
            "--evidence-root",
            "old-evidence",
        ]), None)
        .unwrap_err();
        assert!(
            error.starts_with("old-evidence is in an old form this build does not read"),
            "{error}"
        );
        assert!(error.contains("outside the resident's custody"), "{error}");
    }
}
