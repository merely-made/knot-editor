use super::*;
use graphshell_door::log_door::HomeId;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Scope {
    persona: PersonaId,
    home: HomeId,
}
impl Scope {
    pub(super) fn new(persona: PersonaId, home: HomeId) -> Self {
        Self { persona, home }
    }
    pub(super) fn read(persona: PersonaId, keys: &PersonalVaultKeys) -> Result<Self, String> {
        let home = match &keys.history {
            Some(h) => h.home_for(persona)?,
            None => HomeId::personal(persona),
        };
        Ok(Self { persona, home })
    }
    pub(super) fn extra(self) -> bool {
        self.home != HomeId::personal(self.persona)
    }
    pub(super) fn prefix(self) -> Option<String> {
        self.extra()
            .then(|| format!("{}/{}", self.persona.as_uuid(), self.home.0))
    }
    pub(super) fn vault(self, root: &Path) -> PathBuf {
        let old = persona_vault_root(root, self.persona);
        if self.extra() {
            root.join(pandect::PERSONAS_DIR)
                .join(self.persona.as_uuid().to_string())
                .join("meres")
                .join(self.home.0.to_string())
                .join(KNOT_VAULT_DIR)
        } else {
            old
        }
    }
    pub(super) fn space(self) -> [u8; 32] {
        if let Some(namespace) = self.prefix() {
            blake3::derive_key("mere.knot.additional-mere.space.v1", namespace.as_bytes())
        } else {
            blake3::derive_key(SPACE_ID_CONTEXT, self.persona.as_uuid().as_bytes())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn same_person_distinct_notebooks() {
        let persona = PersonaId::new();
        let root = Path::new("data");
        let default = Scope {
            persona,
            home: HomeId::personal(persona),
        };
        let extra = Scope {
            persona,
            home: HomeId(uuid::Uuid::new_v4()),
        };
        let second = Scope {
            persona,
            home: HomeId(uuid::Uuid::new_v4()),
        };
        assert_eq!(default.vault(root), persona_vault_root(root, persona));
        assert_eq!(
            default.space(),
            blake3::derive_key(SPACE_ID_CONTEXT, persona.as_uuid().as_bytes())
        );
        assert_eq!(default.prefix(), None);
        assert!(!extra.vault(root).starts_with(default.vault(root)));
        assert_ne!(extra.vault(root), second.vault(root));
        assert_ne!(extra.prefix(), second.prefix());
        assert_ne!(default.space(), extra.space());
        assert_ne!(extra.space(), second.space());
        assert_ne!(
            extra.space(),
            Scope {
                persona: PersonaId::new(),
                ..extra
            }
            .space()
        );
    }
}
