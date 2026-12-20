use knot_capture::{
    KnotPersonaDisplayV1, KnotRetainEncryptionV1, KnotRetainError, KnotRetainPort,
    KnotRetainReceiptV1, KnotRetainTargetV1,
};

use crate::{KnotEncryptionProfile, KnotFileCapturePort, KnotFileRevisionV1};

pub struct KnotResidentRetainPort {
    target: KnotRetainTargetV1,
    port: KnotFileCapturePort,
}

impl KnotResidentRetainPort {
    pub fn new(
        persona: KnotPersonaDisplayV1,
        port: KnotFileCapturePort,
    ) -> Result<Self, KnotRetainError> {
        let destination = port.destination().map_err(retain_error)?;
        Ok(Self {
            target: KnotRetainTargetV1 {
                persona,
                space_id: destination.space_id,
                writer: destination.writer,
                encryption: encryption(destination.encryption),
            },
            port,
        })
    }
}

impl KnotRetainPort for KnotResidentRetainPort {
    fn target(&self) -> &KnotRetainTargetV1 {
        &self.target
    }

    fn retain_reviewed(
        &self,
        expected_target: &KnotRetainTargetV1,
        revision: KnotFileRevisionV1,
    ) -> Result<KnotRetainReceiptV1, KnotRetainError> {
        if expected_target != &self.target {
            return Err(KnotRetainError(
                "selected retain destination no longer matches this host capability".into(),
            ));
        }

        let destination = self.port.destination().map_err(retain_error)?;
        let live_target = KnotRetainTargetV1 {
            persona: self.target.persona.clone(),
            space_id: destination.space_id,
            writer: destination.writer,
            encryption: encryption(destination.encryption),
        };
        if live_target != self.target {
            return Err(KnotRetainError(
                "resident retain destination changed; select its current destination before retaining"
                    .into(),
            ));
        }

        let prepared = self.port.prepare(revision).map_err(retain_error)?;
        let prepared_destination = prepared.destination();
        if prepared_destination.space_id != self.target.space_id
            || prepared_destination.writer != self.target.writer
            || encryption(prepared_destination.encryption) != self.target.encryption
        {
            return Err(KnotRetainError(
                "resident retain destination changed while preparing the reviewed revision".into(),
            ));
        }
        let receipt = self.port.retain(&prepared).map_err(retain_error)?;
        Ok(KnotRetainReceiptV1 {
            target: self.target.clone(),
            document_id: receipt.document_id,
            operation: receipt.operation,
            already_retained: receipt.already_retained,
        })
    }
}

fn encryption(profile: KnotEncryptionProfile) -> KnotRetainEncryptionV1 {
    match profile {
        KnotEncryptionProfile::PersonalVaultV1 => KnotRetainEncryptionV1::PersonalVaultV1,
        KnotEncryptionProfile::CommonsDataV1 => KnotRetainEncryptionV1::CommonsDataV1,
    }
}

fn retain_error(error: impl std::fmt::Display) -> KnotRetainError {
    KnotRetainError(error.to_string())
}
