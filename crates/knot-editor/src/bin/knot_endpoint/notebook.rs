//! Offer one additional local notebook. Does not enroll a peer, enable
//! replication, add a viewer or change the resident's provider policy.
use graphshell_door::{
    log_door::HomeId, projection_offer::PROJECTION_PROVIDER_ROUTE, projection_provider,
};
use ostiary::{
    app_admission::{AppId, AppRouteId, configured_app_endpoint},
    app_client::AppConnection,
};
use personae::PersonaId;
use std::ffi::OsString;
use std::path::PathBuf;

pub(super) fn run(args: &[OsString]) -> Result<(), String> {
    let [_, root, persona, home, max] = args else {
        return Err("usage: knot_endpoint notebook-provider <root> <persona UUID> <additional Mere UUID> <source byte limit>".into());
    };
    let id = |s: &OsString| {
        s.to_str()
            .and_then(|s| uuid::Uuid::parse_str(s).ok())
            .filter(|id| !id.is_nil())
            .ok_or("invalid ID")
    };
    let persona = PersonaId::from_uuid(id(persona)?);
    let home = HomeId(id(home)?);
    let max = max
        .to_str()
        .and_then(|m| m.parse::<u64>().ok())
        .filter(|v| *v > 0)
        .ok_or("invalid source byte limit")?;
    if home == HomeId::personal(persona) {
        return Err("Use the existing knot provider for the personal default".into());
    }
    let route = AppRouteId::new(format!("knot/{}/{}", persona.as_uuid(), home.0))
        .map_err(|e| e.to_string())?;
    let root = PathBuf::from(root);
    let rt = tokio::runtime::Runtime::new().map_err(|e| e.to_string())?;
    rt.block_on(async move {
        let app = AppId::new(knot_editor::KNOT_APP_ID);
        let endpoint = configured_app_endpoint();
        let declaration = knot_editor::declaration::offering(route.clone(), "Knot");
        let provider = AppRouteId::new(PROJECTION_PROVIDER_ROUTE).map_err(|e| e.to_string())?;
        let connection =
            AppConnection::open_declared_route_at(&endpoint, app, provider, declaration)
                .await
                .map_err(|e| e.to_string())?;
        let _imports = knot_editor::imports::serve(&root, persona, max)?;
        let source = tokio::task::spawn_blocking(move || {
            let keys = knot_editor::PersonalVaultKeys::from_djinn_in(persona, None, home)?;
            knot_editor::StartupUnlockedPersonalVault::open(root, persona, keys, [])?
                .into_resident_source()
        })
        .await
        .map_err(|e| e.to_string())??;
        projection_provider::serve(connection, route, "Knot".into(), 8, move |_| {
            Ok(source.session(Some(knot_editor::KnotWriteGrant::new(max))))
        })
        .await
        .map_err(|e| e.to_string())
    })
}
