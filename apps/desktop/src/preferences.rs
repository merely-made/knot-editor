use crate::appearance::Appearance;
use crate::collapse::CollapsePreferences;
use cambium::preferences::PreferenceChoices;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::io::Write;
use std::path::{Path, PathBuf};

pub const PREFERENCES_FILE: &str = "preferences.json";
pub const PREFERENCES_VERSION: u32 = 1;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DesktopPreferences {
    pub version: u32,
    pub appearance: StoredAppearance,
    /// Contrast, text size and motion where a person wants them other than the system has them.
    pub own_preferences: PreferenceChoices,
    pub collapse: CollapsePreferences,
    pub graph_layout: String,
    pub graph_folds: std::collections::BTreeMap<String, Vec<incipit::curation::FoldRecord>>,
    pub recovery_days: u16,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub embedding: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub context_navigation: Option<Value>,
    #[serde(flatten)]
    pub other: Map<String, Value>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct StoredAppearance {
    #[serde(flatten)]
    pub known: Appearance,
    #[serde(flatten)]
    pub other: Map<String, Value>,
}

impl Default for DesktopPreferences {
    fn default() -> Self {
        Self {
            version: PREFERENCES_VERSION,
            appearance: StoredAppearance::default(),
            own_preferences: PreferenceChoices::default(),
            collapse: CollapsePreferences::default(),
            graph_layout: mere_view::DEFAULT_LAYOUT.to_owned(),
            graph_folds: Default::default(),
            recovery_days: 30,
            embedding: None,
            context_navigation: None,
            other: Map::new(),
        }
    }
}

impl DesktopPreferences {
    pub fn load(path: &Path) -> Result<Self, String> {
        let text = match std::fs::read_to_string(path) {
            Ok(text) => text,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return Ok(Self::default());
            },
            Err(error) => return Err(format!("{}: {error}", path.display())),
        };
        let mut preferences: Self =
            serde_json::from_str(&text).map_err(|error| format!("{}: {error}", path.display()))?;
        if preferences.appearance.other.contains_key("wide") {
            return Err(format!(
                "{} is in an old form this build does not read (the wide appearance key, before \
                 measure); it is left as it is",
                path.display()
            ));
        }
        let appearance = &mut preferences.appearance.known;
        preferences.recovery_days = preferences.recovery_days.clamp(1, 90);
        preferences.collapse.normalize();
        appearance.font_size = appearance
            .font_size
            .clamp(Appearance::MIN_FONT_SIZE, Appearance::MAX_FONT_SIZE);
        Ok(preferences)
    }

    pub fn save(&self, path: &Path) -> Result<(), String> {
        let fail = |error: &dyn std::fmt::Display| format!("{}: {error}", path.display());
        if let Some(parent) = path
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
        {
            std::fs::create_dir_all(parent).map_err(|error| fail(&error))?;
        }
        let mut text = serde_json::to_string_pretty(self).map_err(|error| fail(&error))?;
        text.push('\n');
        let temporary = temporary_path(path);
        let written = std::fs::File::create(&temporary).and_then(|mut file| {
            file.write_all(text.as_bytes())?;
            file.sync_all()
        });
        if let Err(error) = written.and_then(|()| std::fs::rename(&temporary, path)) {
            let _ = std::fs::remove_file(&temporary);
            return Err(fail(&error));
        }
        Ok(())
    }
}

fn temporary_path(path: &Path) -> PathBuf {
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(".tmp");
    path.with_file_name(name)
}

#[derive(Debug)]
pub struct PreferencesStore {
    path: PathBuf,
    saved: DesktopPreferences,
    unreadable: Option<String>,
}

impl PreferencesStore {
    pub fn open(path: PathBuf) -> Self {
        let (saved, unreadable) = match DesktopPreferences::load(&path) {
            Ok(saved) => (saved, None),
            Err(why) => (DesktopPreferences::default(), Some(why)),
        };
        Self {
            path,
            saved,
            unreadable,
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn preferences(&self) -> &DesktopPreferences {
        &self.saved
    }

    pub fn context_navigation<T: serde::de::DeserializeOwned>(&self) -> Result<Option<T>, String> {
        self.saved
            .context_navigation
            .as_ref()
            .map(|value| {
                serde_json::from_value(value.clone()).map_err(|error| {
                    format!(
                        "{}: invalid context navigation: {error}",
                        self.path.display()
                    )
                })
            })
            .transpose()
    }

    pub fn save_context_navigation<T: Serialize>(
        &mut self,
        navigation: &T,
    ) -> Result<bool, String> {
        let value = serde_json::to_value(navigation).map_err(|error| error.to_string())?;
        if self.saved.context_navigation.as_ref() == Some(&value) {
            return Ok(false);
        }
        if let Some(why) = &self.unreadable {
            return Err(format!(
                "the preferences file could not be read ({why}); reset it in Appearance to save again"
            ));
        }
        let mut next = self.saved.clone();
        next.context_navigation = Some(value);
        next.save(&self.path)?;
        self.saved = next;
        Ok(true)
    }

    pub fn workspace_forme(&self) -> Option<Value> {
        self.saved.other.get("workspace_forme").cloned()
    }

    pub fn save_workspace_forme(
        &mut self,
        baseline: Option<&Value>,
        value: &Value,
    ) -> Result<(), String> {
        if let Some(why) = &self.unreadable {
            return Err(format!("Preferences could not be read: {why}"));
        }
        let mut next = DesktopPreferences::load(&self.path)?;
        if next.other.get("workspace_forme") != baseline {
            self.saved = next;
            return Err(
                "The saved workspace changed elsewhere; discard this draft and unlock again".into(),
            );
        }
        next.other.insert("workspace_forme".into(), value.clone());
        next.save(&self.path)?;
        self.saved = next;
        Ok(())
    }

    pub fn unreadable(&self) -> Option<&str> {
        self.unreadable.as_deref()
    }

    pub fn written_by_newer(&self) -> Option<String> {
        let found = self.saved.version;
        (found > PREFERENCES_VERSION).then(|| {
            format!(
                "Preferences were written by a newer Knot (file version {found}, this Knot writes \
                 version {PREFERENCES_VERSION}); settings this Knot does not know are kept."
            )
        })
    }

    pub fn save_appearance(&mut self, appearance: &Appearance) -> Result<bool, String> {
        if self.saved.appearance.known == *appearance {
            return Ok(false);
        }
        if let Some(why) = &self.unreadable {
            return Err(format!(
                "the preferences file could not be read ({why}); reset it in Appearance to save again"
            ));
        }
        let mut next = self.saved.clone();
        next.appearance.known = appearance.clone();
        next.save(&self.path)?;
        self.saved = next;
        Ok(true)
    }

    pub fn save_own_preferences(&mut self, choices: PreferenceChoices) -> Result<bool, String> {
        if self.saved.own_preferences == choices {
            return Ok(false);
        }
        if let Some(why) = &self.unreadable {
            return Err(format!(
                "the preferences file could not be read ({why}); reset it in Appearance to save again"
            ));
        }
        let mut next = self.saved.clone();
        next.own_preferences = choices;
        next.save(&self.path)?;
        self.saved = next;
        Ok(true)
    }

    pub fn save_graph_folds(
        &mut self,
        scope: &str,
        folds: &[incipit::curation::FoldRecord],
    ) -> Result<(), String> {
        if let Some(why) = &self.unreadable {
            return Err(format!("preferences are unreadable: {why}"));
        }
        let mut next = self.saved.clone();
        next.graph_folds.insert(scope.to_owned(), folds.to_vec());
        next.save(&self.path)?;
        self.saved = next;
        Ok(())
    }

    pub fn save_graph_layout(&mut self, layout: &str) -> Result<bool, String> {
        if self.saved.graph_layout == layout {
            return Ok(false);
        }
        if let Some(why) = &self.unreadable {
            return Err(format!(
                "the preferences file could not be read ({why}); reset it in Appearance to save again"
            ));
        }
        let mut next = self.saved.clone();
        next.graph_layout = layout.to_owned();
        next.save(&self.path)?;
        self.saved = next;
        Ok(true)
    }

    pub fn save_collapse(&mut self, collapse: &CollapsePreferences) -> Result<bool, String> {
        let mut collapse = collapse.clone();
        for (key, value) in &self.saved.collapse.other {
            collapse
                .other
                .entry(key.clone())
                .or_insert_with(|| value.clone());
        }
        collapse.normalize();
        if self.saved.collapse == collapse {
            return Ok(false);
        }
        if let Some(why) = &self.unreadable {
            return Err(format!(
                "the preferences file could not be read ({why}); reset it in Appearance to save again"
            ));
        }
        let mut next = self.saved.clone();
        next.collapse = collapse;
        next.save(&self.path)?;
        self.saved = next;
        Ok(true)
    }

    pub fn save_recovery_days(&mut self, days: u16) -> Result<bool, String> {
        if !matches!(days, 7 | 30 | 90) {
            return Err("recovery retention must be 7, 30, or 90 days".into());
        }
        if self.saved.recovery_days == days {
            return Ok(false);
        }
        if let Some(why) = &self.unreadable {
            return Err(format!(
                "the preferences file could not be read ({why}); reset it in Appearance to save again"
            ));
        }
        let mut next = self.saved.clone();
        next.recovery_days = days;
        next.save(&self.path)?;
        self.saved = next;
        Ok(true)
    }

    pub fn reset(
        &mut self,
        appearance: &Appearance,
        own_preferences: PreferenceChoices,
    ) -> Result<(), String> {
        let mut next = DesktopPreferences {
            own_preferences,
            ..DesktopPreferences::default()
        };
        next.appearance.known = appearance.clone();
        next.save(&self.path)?;
        self.saved = next;
        self.unreadable = None;
        Ok(())
    }
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod catalog_fold_tests;
