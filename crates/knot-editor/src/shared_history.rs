use std::sync::Arc;

use async_trait::async_trait;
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
pub struct SharedHistory(HeldLog);

impl SharedHistory {
    pub fn open(persona: PersonaId) -> Result<Self, String> {
        Self::open_at(configured_app_endpoint(), persona)
    }

    pub fn open_at(endpoint: String, persona: PersonaId) -> Result<Self, String> {
        HeldLog::open(LogUse {
            endpoint,
            app: AppId::new(crate::KNOT_APP_ID),
            declaration: crate::declaration::app_declaration(),
            domain: NOTES_DOMAIN.into(),
            persona: persona.as_uuid().to_string(),
        })
        .map(Self)
        .map_err(|error| format!("djinn did not open this persona's Knot history: {error}"))
    }

    pub(crate) fn backend(&self) -> KeptBackend {
        Arc::new(self.0.clone())
    }

    pub(crate) fn turns(&self) -> Arc<dyn SharedTurns> {
        Arc::new(Turns(self.0.clone()))
    }
}
