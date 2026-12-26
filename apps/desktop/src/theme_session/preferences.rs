//! Knot looks as the system wants, until a person has chosen otherwise for Knot alone.
use super::*;
use cambium::preferences::{Preference, PreferenceChoices, preference_rows};

impl DesktopState {
    pub fn choose_preferences(&mut self, choices: PreferenceChoices) {
        self.theme_session.looks.choices = choices;
        self.theme_session.request_stylesheet_update();
        self.save_own_preferences();
    }
}

pub(super) fn follow(ctx: &mut Ctx<'_>) {
    ctx.follow_preferences(
        |state| state.theme_session.looks,
        |state, system| {
            state.theme_session.looks.system = system;
            state.theme_session.request_stylesheet_update();
        },
    );
}

pub(crate) fn system_scheme_label(state: &DesktopState) -> String {
    Preference::Scheme.system_label(state.theme_session.looks.system)
}

/// Light or dark stands with the modes of a theme, which has more than the two.
pub(super) fn rows(state: &DesktopState) -> DesktopView {
    let looks = state.theme_session.looks;
    Box::new(preference_rows(
        looks.choices,
        looks.system,
        &[
            Preference::Contrast,
            Preference::TextScale,
            Preference::Motion,
        ],
        |state: &mut DesktopState, choices| state.choose_preferences(choices),
    ))
}
