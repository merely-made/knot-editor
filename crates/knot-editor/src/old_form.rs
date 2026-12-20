pub fn refusal(file: impl std::fmt::Display, form: &str) -> String {
    format!("{file} is in an old form this build does not read ({form}); it is left as it is")
}
