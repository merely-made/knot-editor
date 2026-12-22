//! The one owned facet a kept document carries: its note profile.
use eidetic::{MereNativeFieldSpec, MereNativeSchemaBuilder, schema_facets::SchemaFacetValidator};
use periplus::FacetId;

pub const FACET: &str = "note.document";
pub const SCHEMA: &str = "turnstone.note/v1";

/// Registers the note profile with an application's own facet schemas.
pub fn register(validator: &mut SchemaFacetValidator) {
    validator.register(
        FacetId::new(FACET),
        MereNativeSchemaBuilder::new(SCHEMA)
            .description("Authored note profile")
            .field("version", MereNativeFieldSpec::U64, true)
            .field("format", MereNativeFieldSpec::String, true)
            .build(),
    );
}

pub(crate) fn validator() -> SchemaFacetValidator {
    let mut validator = SchemaFacetValidator::new();
    register(&mut validator);
    validator
}
