use crate::{CollectionError, CollectionItem, CollectionItemExt, ItemKind};

pub const SCHEMA: &str = "knot.selected-content/v1";

pub fn export_selected_content(
    item: &CollectionItem,
) -> Result<serde_json::Value, CollectionError> {
    item.validate()?;
    if matches!(
        item.kind,
        ItemKind::ProjectionRecipe | ItemKind::MetreAlignment
    ) {
        return Err(CollectionError::Invalid(
            "scene and relationship recipes require a typed export adapter".into(),
        ));
    }
    Ok(serde_json::json!({
        "schema": SCHEMA, "id": item.id, "kind": item.kind,
        "label": item.label, "text": item.text,
        "document_source": item.document_source, "pack_sources": item.pack_sources,
        "tags": item.tags,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::DocumentAnchor;

    #[test]
    fn selected_text_preserves_native_anchor_but_omits_private_material() {
        let source = "private prefix; café; private suffix";
        let start = source.find("café").unwrap();
        let item = CollectionItem::new(ItemKind::Passage, "Coffee", "café")
            .with_document_source(
                DocumentAnchor::capture(
                    "mere://knot/document/coffee",
                    source,
                    start..start + "café".len(),
                )
                .unwrap(),
            )
            .with_author_notes("private author's notes")
            .with_tags(["coffee"]);
        let export = export_selected_content(&item).unwrap();
        let json = serde_json::to_string(&export).unwrap();
        assert!(!json.contains("private"));
        assert!(!json.contains("author_notes"));
        assert_eq!(export["text"], "café");
        assert_eq!(export["document_source"]["byte_span"]["end"], start + 5);
        assert_eq!(export["tags"][0], "coffee");
        assert_eq!(
            export["document_source"]["source_hash"],
            blake3::hash(source.as_bytes()).to_hex().to_string()
        );
    }
}
