use crate::{ReadingBudget, ReadingError, ReadingInput, ReadingResult, ReadingScript};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BudgetSupport {
    NativeOperations,
    ExternalIsolation,
    None,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ReadingBackendDescriptor {
    pub id: &'static str,
    pub version: &'static str,
    pub budget_support: BudgetSupport,
}

pub trait ReadingBackend: Send {
    fn descriptor(&self) -> ReadingBackendDescriptor;

    fn run(
        &mut self,
        script: &ReadingScript,
        input: &ReadingInput,
        budget: ReadingBudget,
    ) -> Result<ReadingResult, ReadingError>;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ReadingProvenanceV1, ReadingRowV1};

    struct FakeBackend;

    impl ReadingBackend for FakeBackend {
        fn descriptor(&self) -> ReadingBackendDescriptor {
            ReadingBackendDescriptor {
                id: "test.fake",
                version: "1",
                budget_support: BudgetSupport::ExternalIsolation,
            }
        }

        fn run(
            &mut self,
            script: &ReadingScript,
            input: &ReadingInput,
            budget: ReadingBudget,
        ) -> Result<ReadingResult, ReadingError> {
            Ok(ReadingResult {
                rows: vec![ReadingRowV1 {
                    label: input.text.clone(),
                    span: Some((0, input.text.len())),
                    document: None,
                }],
                notes: Vec::new(),
                provenance: ReadingProvenanceV1 {
                    source: input.source.clone(),
                    script_name: script.name.clone(),
                    script_hash: script.hash,
                    ops_used: 0,
                    elapsed_micros: 0,
                    budget,
                },
            })
        }
    }

    #[test]
    fn host_dispatches_a_typed_fake_without_vm_values() {
        let input = ReadingInput::from_text("memory:fake", "djot", "one reading");
        let script = ReadingScript::new("fake", "unused");
        let budget = ReadingBudget::default();
        let mut backend: Box<dyn ReadingBackend> = Box::new(FakeBackend);
        assert_eq!(backend.descriptor().id, "test.fake");
        let result = backend.run(&script, &input, budget).unwrap();
        assert_eq!(result.rows[0].label, "one reading");
        assert_eq!(result.rows[0].span, Some((0, 11)));
        assert_eq!(result.provenance.source, input.source);
        assert_eq!(result.provenance.script_hash, script.hash);
    }
}
