//! One private application route on the resident: a card of records, resources and commands.
use chirograph::{
    CarrierRequestBody, CarrierResponseBody, ContentHash, IntentInvocation, IntentResult,
    PortableCardV1, ProjectionRequest,
};
use graphshell_door::projection::AppBrokerClient;
use ostiary::{
    app_admission::{AppId, AppRouteId},
    declaration::AppDeclaration,
};

/// How an application introduces itself to the resident.
#[derive(Clone)]
pub struct App {
    pub id: String,
    pub declaration: AppDeclaration,
}

pub struct ResidentRoute {
    client: AppBrokerClient,
    projection: ProjectionRequest,
    observed: Option<(scenotime::SceneEpoch, scenotime::Revision)>,
}

impl ResidentRoute {
    pub async fn connect(app: &App, route: &str, session: &str) -> Result<Self, String> {
        let mut client = AppBrokerClient::open_declared_route(
            AppId::new(&app.id),
            AppRouteId::new(route).map_err(err)?,
            app.declaration.clone(),
        )
        .await
        .map_err(err)?;
        let opened = client.open_session().await.map_err(err)?;
        let projection = opened
            .descriptor
            .projections
            .into_iter()
            .find(|p| p.request.session.0 == session)
            .ok_or_else(|| format!("the resident did not offer {session}"))?
            .request;
        Ok(Self {
            client,
            projection,
            observed: None,
        })
    }

    pub async fn resource(&mut self, resource: ContentHash) -> Result<Vec<u8>, String> {
        self.client
            .resource(self.projection.session.clone(), resource)
            .await
            .map_err(err)
    }

    /// Reads the current card's records: a header first, then one resource each.
    pub async fn records(&mut self) -> Result<Vec<Vec<u8>>, String> {
        let snapshot = self
            .client
            .snapshot(self.projection.clone())
            .await
            .map_err(err)?;
        let offer = snapshot
            .presentation
            .offers
            .values()
            .flatten()
            .next()
            .ok_or("the resident's list is unavailable")?
            .resource;
        let card: PortableCardV1 =
            serde_json::from_slice(&self.resource(offer).await?).map_err(err)?;
        let mut records = Vec::new();
        for media in card.media {
            records.push(self.resource(media).await?);
        }
        self.observed = Some((snapshot.scene.epoch, snapshot.scene.revision));
        Ok(records)
    }

    pub async fn act(&mut self, intent: &str, payload: Vec<u8>) -> Result<(), String> {
        let (epoch, revision) = self.observed.ok_or("open the list first")?;
        let reply = self
            .client
            .request_body(CarrierRequestBody::Intent(IntentInvocation {
                session: self.projection.session.clone(),
                target: sceno::InstanceId(0),
                observed_epoch: epoch,
                observed_revision: revision,
                intent: intent.into(),
                payload,
            }))
            .await
            .map_err(err)?;
        match reply {
            CarrierResponseBody::Intent(IntentResult::Accepted) => Ok(()),
            CarrierResponseBody::Intent(IntentResult::Rejected { reason }) => Err(reason),
            _ => Err("the resident did not confirm the action".into()),
        }
    }
}

fn err(error: impl std::fmt::Display) -> String {
    error.to_string()
}
