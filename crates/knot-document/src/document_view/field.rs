use super::{KnotDocumentSurfaceState, KnotDocumentView};
#[cfg(feature = "highlight")]
use cambium::{Highlight, highlighted_textarea};
use cambium::{StyleRange, TextInput, el, lens, map_message_result, textarea_typed};

pub(super) fn editable(highlight_note: bool, markdown: Vec<StyleRange>) -> KnotDocumentView {
    // Recording TextInput commands transfers undo ownership to the
    // caller, even during layout. Observe the public key intent instead.
    let key = std::rc::Rc::new(std::cell::RefCell::new(None));
    let observed = key.clone();
    let body = el("div", {
        let before = std::rc::Rc::new(std::cell::RefCell::new(None));
        let capture = before.clone();
        map_message_result(
            lens(
                move |input: &mut TextInput| {
                    editable_document_textarea(input, highlight_note, &markdown)
                        .attr("aria-label", "Document text")
                },
                move |state: &mut KnotDocumentSurfaceState| {
                    *capture.borrow_mut() = Some((
                        state.capture_edit(),
                        state.session.input().draft_facets().cloned(),
                    ));
                    state.input_mut_for_editable_view()
                },
            ),
            move |state: &mut KnotDocumentSurfaceState, result| {
                if let Some((old, facets)) = before.borrow_mut().take() {
                    let live = state.session.input();
                    let seen = key.borrow_mut().take();
                    if old.0.source() != live.text() || facets.as_ref() != live.draft_facets() {
                        state.session.source_version.advance();
                        state.observe_key(old, seen);
                    }
                }
                result
            },
        )
    })
    .attr("class", "knot-document-body");
    Box::new(
        cambium::on_key(
            body,
            move |_: &mut KnotDocumentSurfaceState, event: cambium::KeyEvent| {
                // Do not take the field's edit request or read the clipboard twice.
                *observed.borrow_mut() = Some(cambium::KeyEvent::with_mods(event.key, event.mods));
            },
        )
        .capture(true)
        .focusable(false),
    )
}

#[cfg(feature = "highlight")]
fn editable_document_textarea(
    input: &TextInput,
    highlight_note: bool,
    markdown: &[StyleRange],
) -> cambium::TextField {
    if highlight_note {
        highlighted_textarea(input, Highlight::Note)
    } else if !markdown.is_empty() {
        cambium::styled_textarea(input, markdown)
    } else {
        textarea_typed(input)
    }
}

#[cfg(not(feature = "highlight"))]
fn editable_document_textarea(
    input: &TextInput,
    _highlight_note: bool,
    _markdown: &[StyleRange],
) -> cambium::TextField {
    textarea_typed(input)
}
