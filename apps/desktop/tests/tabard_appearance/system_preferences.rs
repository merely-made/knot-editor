use super::*;
use cambium::preferences::{Contrast, Motion, Preferences, Scheme};

fn settle(host: &mut Host) {
    for _ in 0..3 {
        host.after_dispatch();
        host.relayout();
    }
}

fn set(host: &mut Host, system: Preferences) {
    host.set_system_preferences(system);
    settle(host);
}

fn pick(host: &mut Host, role: &str, name: &str) {
    let control = Selector::role(role).with_attr("aria-label", name);
    let control = match role {
        "button" => Selector::role(role).containing(name),
        _ => control,
    };
    assert!(host.click_on(&control), "{role} {name}");
    settle(host);
}

/// The mode that is shown, and that the page has its colours.
fn shown(host: &Host) -> Mode {
    let state = host.state();
    let now = state.theme_session.resolve(&state.appearance);
    let ThemePresentation::Derived(colors) = now.presentation else {
        panic!("a theme without a sheet of its own")
    };
    let palette = colors.palette;
    rendered_color(host, "knot-workspace", "background-color", palette.bg);
    // Cambium's own parts have the theme's colours as well.
    let scope = "cambium-scope-controls";
    rendered_color(host, scope, "background-color", palette.surface);
    let area = "knot-writing-area";
    rendered_color(host, area, "background-color", palette.surface);
    rendered_color(host, area, "color", palette.text);
    now.mode
}

#[test]
fn knot_looks_as_the_system_wants_until_a_person_decides_for_it() {
    let dir = tempdir().unwrap();
    let library = dir.path().join("themes.json");
    let prefs = dir.path().join("preferences.json");
    let strong = Preferences {
        contrast: Contrast::More,
        motion: Motion::Reduced,
        ..Preferences::default()
    };
    let strong_night = Preferences {
        scheme: Some(Scheme::Dark),
        ..strong
    };
    let mut host = launch(&library, &prefs);
    assert_eq!(shown(&host), Mode::Light);
    set(&mut host, strong);
    assert_eq!(shown(&host), Mode::HcLight);
    set(&mut host, strong_night);
    assert_eq!(
        shown(&host),
        Mode::HcLight,
        "light or dark stays the person's until they leave it to the system"
    );

    appearance(&mut host);
    pick(&mut host, "button", "As in the system (dark)");
    assert_eq!(shown(&host), Mode::HcDark);
    pick(&mut host, "radio", "Normal");
    assert_eq!(shown(&host), Mode::Dark);
    pick(&mut host, "radio", "150%");
    assert_eq!(host.preferences().text_scale, 1.5);
    assert_eq!(host.preferences().motion, Motion::Reduced);
    pick(&mut host, "radio", "Full");
    assert_eq!(host.preferences().motion, Motion::Full);

    let mut again = launch(&library, &prefs);
    set(&mut again, strong_night);
    assert_eq!(shown(&again), Mode::Dark);
    let now = again.preferences();
    assert_eq!((now.text_scale, now.motion), (1.5, Motion::Full));
    set(&mut again, strong);
    assert_eq!(shown(&again), Mode::Light);
    appearance(&mut again);
    pick(&mut again, "button", "Dark");
    assert_eq!(shown(&again), Mode::Dark);
}

#[test]
fn a_saved_theme_follows_the_system_as_it_was_when_it_was_applied() {
    let dir = tempdir().unwrap();
    let library = dir.path().join("themes.json");
    let prefs = dir.path().join("preferences.json");
    let theme = saved_theme(&library, false);
    let mut host = launch(&library, &prefs);
    let mut choice = ThemeChoice::new(&theme.id, Some(Mode::Light));
    choice.scheme_by_system = true;
    host.update(|state| state.select_theme_choice(Ok(choice)));
    settle(&mut host);
    let mut other = theme.clone();
    other.seeds.neutral = tinct::Srgb::rgb(90, 20, 20);
    ThemeLibraryStore::load(&library)
        .unwrap()
        .save(&[other])
        .unwrap();
    for (scheme, mode) in [(Scheme::Dark, Mode::Dark), (Scheme::Light, Mode::Light)] {
        set(
            &mut host,
            Preferences {
                scheme: Some(scheme),
                ..Preferences::default()
            },
        );
        assert_eq!(shown(&host), mode);
        let exact = theme.palette_for_mode(&mode).unwrap().palette;
        rendered_color(&host, "knot-workspace", "background-color", exact.bg);
    }
    assert!(
        std::fs::read_to_string(&prefs)
            .unwrap()
            .contains("\"scheme_by_system\": true")
    );
}
