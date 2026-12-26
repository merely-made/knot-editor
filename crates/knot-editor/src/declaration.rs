use ostiary::app_admission::AppRouteId;
use castellan_client::custody::CUSTODY_ROUTE;
use ostiary::declaration::{
    AppDeclaration, CustodyOperation, CustodyUse, EpochUse, NamePattern, OfferedProjection,
    SaltPattern, SaltUse,
};

use crate::PersonalVaultKeys;

pub const MERE_ROUTE_PREFIX: &str = "mere/";
pub const RESERVOIR_ROUTE: &str = graphshell_door::domain_door::RESIDENT_RESERVOIR_ROUTE;
pub const PUBLISHED_SITE_ROUTE: &str = "published-site-v1";
pub const PROJECTION_PROVIDER_ROUTE: &str = "mere.projection-provider";
pub const BLOB_CUSTODY_ROUTE: &str = "blob-custody-v1";

/// The machine key that signs kept document versions. `knot-versions` names the same one.
pub const VERSION_SIGNING_LABEL: &str = "document-versions";

/// The main key's derived key that signed versions kept before that, which must still open.
pub const VERSION_SIGNING_SALT: &str = "turnstone.document-retention.v1";

/// The scope custody seals kept versions under. Without one it refuses to seal them.
const SEAL_SCOPE: &str = "knot-editor.retained-content/custody-v1";

pub fn claim_launch() {
    let _ = ostiary::launch::claim();
}

pub fn app_declaration() -> AppDeclaration {
    AppDeclaration {
        routes: vec![
            NamePattern::exact(CUSTODY_ROUTE),
            NamePattern::prefix(MERE_ROUTE_PREFIX),
            NamePattern::exact(RESERVOIR_ROUTE),
            NamePattern::exact(PUBLISHED_SITE_ROUTE),
            NamePattern::exact(PROJECTION_PROVIDER_ROUTE),
            NamePattern::exact(BLOB_CUSTODY_ROUTE),
        ],
        offers: Vec::new(),
        custody: CustodyUse {
            operations: [
                CustodyOperation::Status,
                CustodyOperation::Roster,
                CustodyOperation::WatchLock,
                CustodyOperation::ReleaseEpochKeys,
                CustodyOperation::DeviceCarrierKey,
                CustodyOperation::DeviceAuthorKey,
                CustodyOperation::DeviceAuthorSign,
                CustodyOperation::Documents,
                CustodyOperation::PublishDeviceEntries,
                CustodyOperation::Attest,
                CustodyOperation::Sign,
                CustodyOperation::Payload,
            ]
            .into(),
            device_labels: vec![
                NamePattern::exact(crate::KNOT_DEVICE_LABEL),
                NamePattern::exact(VERSION_SIGNING_LABEL),
            ],
            epoch: PersonalVaultKeys::requests()
                .into_iter()
                .map(|request| EpochUse {
                    context: request.context,
                    device_bound: request.device_bound,
                    secret: !request.public_only,
                })
                .collect(),
            acts: vec![SaltUse::persona(SaltPattern::Exact(VERSION_SIGNING_SALT.into()))],
            payload_scope: Some(SEAL_SCOPE.into()),
            ..CustodyUse::default()
        },
    }
}

pub fn offering(route: AppRouteId, label: impl Into<String>) -> AppDeclaration {
    let mut declaration = app_declaration();
    declaration.offers.push(OfferedProjection {
        route,
        label: label.into(),
    });
    declaration
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_declaration_names_exactly_what_knot_asks_custody_for() {
        let declaration = app_declaration();
        assert!(declaration.validate().is_ok());
        for request in PersonalVaultKeys::requests() {
            assert!(
                declaration
                    .custody
                    .epoch
                    .iter()
                    .any(|used| used.covers(&request.context, request.device_bound, request.public_only)),
                "{} is requested but undeclared",
                request.context
            );
        }
        assert_eq!(declaration.custody.epoch.len(), PersonalVaultKeys::requests().len());
        assert!(
            declaration
                .custody
                .epoch
                .iter()
                .all(|used| used.context == crate::VAULT_KEY_CONTEXT),
            "no writer seed is declared (D90)"
        );
        assert_eq!(
            declaration.custody.acts,
            [SaltUse::persona(SaltPattern::Exact(VERSION_SIGNING_SALT.into()))],
            "Knot uses the persona key only for kept versions"
        );
        for label in ["knot", VERSION_SIGNING_LABEL] {
            assert!(declaration.custody.device_labels.iter().any(|named| named.matches(label)));
        }
        assert!(declaration.declares_route(&AppRouteId::new("mere/notes").unwrap()));
        assert!(declaration.declares_route(&AppRouteId::new(RESERVOIR_ROUTE).unwrap()));
        assert!(!declaration.declares_route(&AppRouteId::new("identity").unwrap()));
    }

    #[test]
    fn an_offer_is_declared_by_route() {
        let route = AppRouteId::new("knot-documents").unwrap();
        let declaration = offering(route.clone(), "Knot directory");
        assert_eq!(declaration.offer(&route).unwrap().label, "Knot directory");
        assert!(app_declaration().offer(&route).is_none());
    }

    #[cfg(feature = "projection-provider")]
    #[test]
    fn the_provider_route_matches_graphshell() {
        assert_eq!(
            PROJECTION_PROVIDER_ROUTE,
            graphshell_door::projection_offer::PROJECTION_PROVIDER_ROUTE
        );
    }

    #[cfg(feature = "door-custody")]
    #[test]
    fn the_blob_route_matches_the_door() {
        assert_eq!(BLOB_CUSTODY_ROUTE, graphshell_door::blob_door::BLOB_CUSTODY_ROUTE);
    }

    #[cfg(feature = "site-handoff")]
    #[test]
    fn the_site_route_matches_the_handoff() {
        assert_eq!(PUBLISHED_SITE_ROUTE, site_host::handoff::PUBLISHED_SITE_ROUTE);
    }
}
