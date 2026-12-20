fn main() {
    use knot_composition::{CollectionItem, DocumentAnchor, ItemKind};
    let source = "private prefix; café; private suffix";
    let start = source.find("café").unwrap();
    let mut item = CollectionItem::new(ItemKind::Passage, "Coffee", "café")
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
    item.id = "knot-coffee".into();
    println!(
        "{}",
        serde_json::to_string_pretty(
            &knot_composition::selected_export::export_selected_content(&item).unwrap()
        )
        .unwrap()
    );
}
