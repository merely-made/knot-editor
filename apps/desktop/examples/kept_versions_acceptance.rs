//! Opens a document whose versions are kept for a synthetic person under the given empty folder.
use std::path::PathBuf;
use std::sync::Arc;

use knot_desktop::kept_versions::{Availability, KeptVersions};
use knot_desktop::{DesktopLaunch, run_desktop_with_targets_and_relations};
use knot_document::KnotDocumentSession;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let root = PathBuf::from(std::env::args_os().nth(1).ok_or("give an empty folder")?);
    if std::fs::read_dir(&root)?.next().is_some() {
        return Err("the folder must be empty".into());
    }
    let path = root.join("river.md");
    std::fs::write(&path, "# River\n\nThe bank was steep.\n")?;
    let versions = Arc::new(knot_versions::fixture::connected_bridge(&root.join("data")));
    run_desktop_with_targets_and_relations(
        DesktopLaunch {
            first: KnotDocumentSession::open(&path)?,
            first_path: Some(path),
            behind: vec![],
            sites: vec![],
            failures: vec![],
            recovery_path: None,
            mere_overlay: None,
            site_history: None,
            kept_versions: Some(Box::new(move |_| {
                Ok(KeptVersions::new(versions, || Availability::Ready(1)))
            })),
        },
        None,
        1_048_576,
        None,
        None,
        vec![],
        vec![],
        None,
        None,
    )?;
    Ok(())
}
