use std::sync::Arc;

use async_trait::async_trait;
use muniment::{Backend, StoreError};
use tokio::sync::{Mutex, OwnedMutexGuard};

pub type KeptBackend = Arc<dyn Backend + Send + Sync>;

#[async_trait]
pub trait SharedTurns: Send + Sync {
    async fn enter(&self) -> Result<Box<dyn Send + Sync>, StoreError>;
}

#[derive(Clone, Default)]
pub(crate) struct MutationGate {
    local: Arc<Mutex<()>>,
    shared: Option<Arc<dyn SharedTurns>>,
}

pub(crate) struct Entered {
    _shared: Option<Box<dyn Send + Sync>>,
    _local: OwnedMutexGuard<()>,
}

impl MutationGate {
    pub(crate) fn shared(turns: Arc<dyn SharedTurns>) -> Self {
        Self {
            local: Arc::default(),
            shared: Some(turns),
        }
    }

    pub(crate) async fn enter(&self) -> Result<Entered, StoreError> {
        let local = self.local.clone().lock_owned().await;
        let shared = match &self.shared {
            Some(turns) => Some(turns.enter().await?),
            None => None,
        };
        Ok(Entered {
            _shared: shared,
            _local: local,
        })
    }
}
