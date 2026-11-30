// Copyright 2026 Mark Alan Boykin
// SPDX-License-Identifier: MPL-2.0

use cambium_genet_winit_host::WindowGeometry;
use std::{fs, io, path::Path};

pub(super) fn load(path: &Path) -> Option<WindowGeometry> {
    let file = fs::File::open(path).ok()?;
    serde_json::from_reader(file).ok()
}

pub(super) fn save(path: &Path, geometry: WindowGeometry) -> io::Result<()> {
    let bytes = serde_json::to_vec(&geometry)?;
    muniment::atomic_file::write_bytes_atomic(path, &bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn placement_survives_relaunch_and_checks_the_current_monitors() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("window.json");
        assert!(load(&path).is_none());
        let geometry = WindowGeometry {
            position: (-1260.0, 80.0),
            size: (1000.0, 630.0),
            maximized: true,
        };
        save(&path, geometry).unwrap();
        let saved = load(&path).unwrap();
        assert_eq!(saved, geometry);
        assert!(saved.is_reachable_on(&[(-1440.0, 0.0, 1440.0, 900.0)]));
        assert!(!saved.is_reachable_on(&[(0.0, 0.0, 1920.0, 1080.0)]));
        fs::write(&path, b"partial").unwrap();
        assert!(load(&path).is_none());
    }
}
