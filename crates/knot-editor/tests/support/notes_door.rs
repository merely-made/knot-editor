use std::path::Path;
use std::time::Duration;

use djinn::door::app_admission::AppRouteGrants;
use mere_resident::domain_registry::DomainRegistry;
use mere_resident::door::app_broker::AppEndpointCatalog;
use mere_resident::resident_mere::MereRoutes;
use mere_resident::resident_reservoir::ResidentReservoir;
use personae::PersonaId;

pub async fn keep_notes(
    root: &Path,
    persona: PersonaId,
    catalog: &AppEndpointCatalog,
    grants: &AppRouteGrants,
) -> (ResidentReservoir, MereRoutes) {
    let reservoir = ResidentReservoir::open_fixture(root, persona)
        .await
        .unwrap();
    let routes = MereRoutes::new(root.into(), persona, catalog.clone(), grants.clone())
        .with_registry(&DomainRegistry::mere_defaults(persona))
        .unwrap();
    routes.load_access(&reservoir).await.unwrap();
    catalog
        .update(|catalog| reservoir.register(catalog, Some(routes.clone())))
        .await
        .unwrap();
    grants.update(|routes| routes.serve(ResidentReservoir::route()));
    (reservoir, routes)
}
