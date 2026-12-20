use super::*;

#[allow(clippy::too_many_arguments)]
pub(super) fn effect_authority(
    resolve: &OsStr,
    run: &OsStr,
    schemes: &OsStr,
    languages: &OsStr,
    max_depth: &OsStr,
    max_ops: &OsStr,
    max_fetch_bytes: &OsStr,
    file_root: Option<&Path>,
) -> knot_editor::KnotEffectAuthority {
    let policy = knot_editor::KnotEffectPolicy {
        resolve: parse_effect_mode(resolve),
        run: parse_effect_mode(run),
        allowed_schemes: parse_csv(schemes),
        allowed_languages: parse_csv(languages),
        max_depth: parse_u64(max_depth, "effect max depth")
            .try_into()
            .expect("effect max depth must fit in u8"),
        max_ops: parse_u64(max_ops, "effect operation limit"),
    };
    let max_bytes = usize::try_from(parse_u64(max_fetch_bytes, "effect fetch byte limit"))
        .expect("effect fetch byte limit must fit in usize");
    knot_editor::effect_fetchers::rooted_effect_authority(policy, file_root, max_bytes)
        .expect("could not admit Knot effect providers")
}

#[cfg(test)]
pub(super) use knot_editor::effect_fetchers::{NetworkEffectFetcher, RoutedEffectFetcher};
