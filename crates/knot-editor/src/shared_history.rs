use std::sync::Arc;

use async_trait::async_trait;
use graphshell_door::log_door::HomeId;
use graphshell_door::log_door::{HeldLog, LogUse};
use knot_sync::{KeptBackend, NOTES_DOMAIN, SharedTurns};
use muniment::StoreError;
use ostiary::app_admission::{AppId, configured_app_endpoint};
use personae::PersonaId;

struct Turns(HeldLog);

#[async_trait]
impl SharedTurns for Turns {
    async fn enter(&self) -> Result<Box<dyn Send + Sync>, StoreError> {
        Ok(Box::new(self.0.enter().await?))
    }
}

#[derive(Clone)]
pub struct SharedHistory(HeldLog, PersonaId, HomeId);

impl SharedHistory {
    pub fn open(persona: PersonaId) -> Result<Self, String> {
        Self::open_at(configured_app_endpoint(), persona)
    }

    pub fn open_at(endpoint: String, persona: PersonaId) -> Result<Self, String> {
        Self::open_at_in(endpoint, persona, HomeId::personal(persona))
    }

    pub(crate) fn home_for(&self, persona: PersonaId) -> Result<HomeId, String> {
        if persona != self.1 {
            return Err("Knot history belongs to another persona".into());
        }
        Ok(self.2)
    }

    /// # Errors
    /// Opening another Mere requires this persona and the exact owner route.
    pub fn open_at_in(endpoint: String, persona: PersonaId, home: HomeId) -> Result<Self, String> {
        HeldLog::open_in(
            LogUse {
                endpoint,
                app: AppId::new(crate::KNOT_APP_ID),
                declaration: crate::declaration::app_declaration(),
                domain: NOTES_DOMAIN.into(),
                persona: persona.as_uuid().to_string(),
            },
            home,
        )
        .map(|log| Self(log, persona, home))
        .map_err(|error| format!("djinn did not open this persona's Knot history: {error}"))
    }

    pub(crate) fn backend(&self) -> KeptBackend {
        Arc::new(self.0.clone())
    }

    pub(crate) fn turns(&self) -> Arc<dyn SharedTurns> {
        Arc::new(Turns(self.0.clone()))
    }
}
