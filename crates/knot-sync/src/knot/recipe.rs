use serde::{Deserialize, Serialize};
use serde_json::value::RawValue;

use crate::composition::CollectionError;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(transparent)]
pub struct RecipeJson(Box<RawValue>);

impl RecipeJson {
    pub fn from_text(text: impl Into<String>) -> Result<Self, serde_json::Error> {
        RawValue::from_string(text.into()).map(Self)
    }

    #[must_use]
    pub fn get(&self) -> &str {
        self.0.get()
    }
}

impl PartialEq for RecipeJson {
    fn eq(&self, other: &Self) -> bool {
        self.get() == other.get()
            || matches!(
                (
                    serde_json::from_str::<serde_json::Value>(self.get()),
                    serde_json::from_str::<serde_json::Value>(other.get()),
                ),
                (Ok(left), Ok(right)) if left == right
            )
    }
}

pub trait RecipeValidator: Send + Sync {
    fn validate(&self, recipe: &RecipeJson) -> Result<(), CollectionError>;
}
