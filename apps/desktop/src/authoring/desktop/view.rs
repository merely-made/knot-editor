use super::*;

fn action(
    label: &'static str,
    id: &'static str,
    command: impl Fn(&mut DesktopState) -> Result<String, String> + 'static,
) -> DesktopView {
    Box::new(
        button(label, move |state: &mut DesktopState, _| {
            state.message = Some(command(state).unwrap_or_else(|e| e));
        })
        .attr("id", id),
    )
}

fn scope_buttons(tool: &Install, scope: Access) -> DesktopView {
    let immediate = tool.allows(scope);
    let label = match (scope, immediate) {
        (Access::Selection, true) => "Apply to selection",
        (Access::Selection, false) => "Review selection",
        (Access::Document, true) => "Apply to whole document",
        (Access::Document, false) => "Review whole document",
    };
    let policy = match (scope, immediate) {
        (Access::Selection, true) => "Require review for selection",
        (Access::Selection, false) => "Allow immediate edits to selection",
        (Access::Document, true) => "Require review for document",
        (Access::Document, false) => "Allow immediate edits to document",
    };
    let run = tool.clone();
    let grant = tool.clone();
    Box::new(
        el(
            "div",
            (
                button(label, move |s: &mut DesktopState, _| {
                    s.message = Some(s.propose_tool(&run, scope).unwrap_or_else(|e| e));
                })
                .attr("aria-label", format!("{label} with {}", tool.name)),
                button(policy, move |s: &mut DesktopState, _| {
                    s.message = Some(s.editing.change(&grant, Some(scope)).unwrap_or_else(|e| e));
                })
                .attr("aria-label", format!("{policy} with {}", tool.name)),
            ),
        )
        .attr("class", "knot-comparison-versions"),
    )
}

fn tool_row(tool: &Install) -> DesktopView {
    let remove = tool.clone();
    Box::new(el(
        "div",
        (
            el("strong", tool.name.clone()),
            span(tool.digest.clone()).attr("class", "knot-pack-line"),
            scope_buttons(tool, Access::Selection),
            scope_buttons(tool, Access::Document),
            button("Remove tool", move |s: &mut DesktopState, _| {
                s.message = Some(s.editing.change(&remove, None).unwrap_or_else(|e| e));
            }),
        ),
    ))
}

fn compare(heading: &'static str, comparison: &Comparison) -> DesktopView {
    let review = comparison.review();
    let edits = review.request().operations.edits();
    let mut details = format!("{} proposed edits", edits.len());
    for edit in edits.iter().take(4) {
        let old: String = review.before()[edit.start..edit.end]
            .chars()
            .take(48)
            .collect();
        let new: String = edit.text.chars().take(48).collect();
        details.push_str(&format!(
            " · {}–{}: {old:?} → {new:?}",
            edit.start, edit.end
        ));
    }
    Box::new(
        el(
            "div",
            (
                el("strong", heading),
                span(details).attr("class", "knot-pack-line"),
                el(
                    "div",
                    (
                        el(
                            "div",
                            (el("h5", "Before"), el("pre", review.before().to_owned())),
                        ),
                        el(
                            "div",
                            (el("h5", "After"), el("pre", review.after().to_owned())),
                        ),
                    ),
                )
                .attr("class", "knot-comparison-versions"),
            ),
        )
        .attr("class", "knot-tool-comparison"),
    )
}

fn review(pending: &Review) -> DesktopView {
    Box::new(
        el(
            "section",
            (
                el("h4", format!("{} · {:?}", pending.tool.name, pending.scope)),
                compare("Original proposal", &pending.original),
                pending
                    .refreshed
                    .as_ref()
                    .map(|item| compare("Refreshed proposal", item)),
                el(
                    "div",
                    (
                        action("Apply reviewed edits", "knot-tool-apply", |s| {
                            s.finish_tool(true)
                        }),
                        action(
                            "Refresh comparison",
                            "knot-tool-refresh",
                            DesktopState::refresh_tool,
                        ),
                        action("Cancel", "knot-tool-cancel", |s| s.finish_tool(false)),
                    ),
                )
                .attr("class", "knot-comparison-versions"),
            ),
        )
        .attr("aria-label", "Review proposed edits"),
    )
}

pub(crate) fn panel(state: &DesktopState) -> DesktopView {
    #[cfg(feature="mere-retention")]
    let meres=Some(crate::meres::view(state));
    #[cfg(not(feature="mere-retention"))]
    let meres:Option<DesktopView>=None;
    let rows = state
        .editing
        .installs
        .iter()
        .map(|t| (t.digest.clone(), tool_row(t)))
        .collect::<Vec<_>>();
    #[cfg(feature = "mere-retention")]
    let recovery = super::super::passages::panel(state);
    #[cfg(not(feature = "mere-retention"))]
    let recovery: Option<DesktopView> = None;
    Box::new(el("section",(
        el("div",(el("h3","Editing tools"),meres)),
        state.editing.pending.as_ref().map(review),
        span("Install a local Wasm text component. Choose what to share each time. Installing a new version resets immediate editing.").attr("class","knot-pack-line"),
        state.editing.error.clone().map(span),
        el("label",("Component file",lens(
            |input: &mut TextInput| text_field_typed(input),
            |s: &mut DesktopState| &mut s.editing.path,
        ))).attr("id","knot-component-path").attr("class","knot-path-field"),
        action("Install editing tool","knot-tool-install",|s| {
            let path = PathBuf::from(s.editing.path.text().trim().trim_matches('"'));
            s.editing.install(&path)
        }),
        el("div",Keyed::new(rows)),
        recovery,
    )).attr("id","knot-editing-tools").attr("aria-label","Editing tools"))
}
