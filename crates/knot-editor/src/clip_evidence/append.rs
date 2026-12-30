/// The exact note an accepted clip should produce. Hosts can verify the
/// result against the old base without searching the note for a quote.
pub struct KnotClipAppend {
    pub source: String,
    pub range: std::ops::Range<usize>,
}

impl KnotClipAppend {
    // Existing V2 endpoint diagnostic, including clients built before a
    // separate completion protocol. Never infer a write from this alone.
    pub(crate) const CITATION_FAILURE: &'static str =
        "Saved the native clip, but citation context was not retained: ";

    /// Recognize only the existing V2 post-save diagnostic on a refused
    /// carrier call. It is a reason to reconcile the original note, not a
    /// receipt. A disconnect or an unrelated error proves nothing.
    pub fn citation_needs_reconciliation(error: &str) -> bool {
        error
            .strip_prefix("the endpoint refused: ")
            .is_some_and(|detail| detail.starts_with(Self::CITATION_FAILURE))
    }

    pub fn new(mut source: String, body: &str) -> Self {
        if !source.is_empty() && !source.ends_with("\n\n") && !source.ends_with("\r\n\r\n") {
            if !source.ends_with('\n') {
                source.push('\n');
            }
            source.push('\n');
        }
        let start = source.len();
        source.push_str(body.trim());
        let range = start..source.len();
        source.push('\n');
        Self { source, range }
    }

    pub fn revision(&self) -> String {
        blake3::hash(self.source.as_bytes()).to_hex().to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_disconnect_or_unrelated_error_does_not_identify_a_citation_failure() {
        let error = format!("{}store", KnotClipAppend::CITATION_FAILURE);
        assert!(KnotClipAppend::citation_needs_reconciliation(&format!(
            "the endpoint refused: {error}"
        )));
        assert!(!KnotClipAppend::citation_needs_reconciliation(&format!(
            "the endpoint is no longer reachable: {error}"
        )));
        assert!(!KnotClipAppend::citation_needs_reconciliation(
            "the endpoint refused: missing grant"
        ));
    }

    #[test]
    fn append_identifies_only_the_new_occurrence_and_preserves_line_endings() {
        for (before, prefix) in [
            ("", ""),
            ("a", "a\n\n"),
            ("a\n", "a\n\n"),
            ("雪\r\n\r\n", "雪\r\n\r\n"),
        ] {
            let append = KnotClipAppend::new(before.into(), " 雪\n");
            assert_eq!(append.source, format!("{prefix}雪\n"));
            assert_eq!(append.range, prefix.len()..prefix.len() + "雪".len());
            assert_eq!(&append.source[append.range.clone()], "雪");
        }
    }
}
