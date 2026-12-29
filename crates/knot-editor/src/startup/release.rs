//! A single custody connection for the lifetime of the open vault. A sync
//! projection can run in Tokio, so the blocking client's runtime lives here.
use super::{KNOT_APP_ID, VAULT_KEY_CONTEXT, custody_error};
use crate::vault::generations::{Release, Selection};
use castellan_client::custody::EpochKeyRequest;
use castellan_client::custody_client::BlockingCustodyClient;
use ostiary::app_admission::AppId;
use personae::PersonaId;
use std::sync::{Arc, mpsc};
use uuid::Uuid;
use zeroize::Zeroizing;

type Answer = Result<(Uuid, Zeroizing<[u8; 32]>), String>;

pub(super) fn worker(persona: PersonaId, label: Option<String>) -> Result<Release, String> {
    let (send, receive) = mpsc::sync_channel::<(Selection, mpsc::Sender<Answer>)>(0);
    std::thread::Builder::new()
        .name("knot-vault-key".into())
        .spawn(move || {
            let mut client = None;
            for (generation, answer) in receive {
                let result = request(&mut client, persona, label.clone(), generation);
                if result.is_err() {
                    // Reconnect only on the next request. Never repeat a refusal.
                    client = None;
                }
                let _ = answer.send(result);
            }
        })
        .map_err(|e| format!("start Knot vault key worker: {e}"))?;
    Ok(Arc::new(move |generation| {
        let (answer, result) = mpsc::channel();
        send.send((generation, answer))
            .map_err(|_| "Knot vault key worker stopped")?;
        result
            .recv()
            .map_err(|_| "Knot vault key request interrupted")?
    }))
}

fn request(
    client: &mut Option<BlockingCustodyClient>,
    persona: PersonaId,
    label: Option<String>,
    selection: Selection,
) -> Answer {
    let client = match client {
        Some(client) => client,
        None => client.insert(
            BlockingCustodyClient::open_declared(
                AppId::new(KNOT_APP_ID),
                crate::declaration::app_declaration(),
            )
            .map_err(custody_error)?,
        ),
    };
    let mut request = EpochKeyRequest::secret(VAULT_KEY_CONTEXT, false);
    match selection {
        Selection::Current => {}
        Selection::Exact(id) => request.generation = Some(id),
        Selection::Unmarked(item) => request.unmarked = Some(item),
    }
    let mut keys = client
        .release_epoch_keys(*persona.as_uuid(), label, vec![request])
        .map_err(custody_error)?;
    let key = keys
        .pop()
        .ok_or("Djinn did not release the Knot vault key")?;
    Ok((key.generation, Zeroizing::new(key.key)))
}
