use knot_sync::{CollectionError, CollectionItem, RecipeJson, RecipeValidator};

use crate::retention::ProjectionRecipeMaterial;

#[derive(Clone, Copy, Debug, Default)]
pub struct ScenomiseRecipes;

impl RecipeValidator for ScenomiseRecipes {
    fn validate(&self, recipe: &RecipeJson) -> Result<(), CollectionError> {
        let material: ProjectionRecipeMaterial =
            serde_json::from_str(recipe.get()).map_err(CollectionError::Malformed)?;
        material.validate()
    }
}

pub trait CollectionItemExt: Sized {
    #[must_use]
    fn with_projection_recipe(self, material: ProjectionRecipeMaterial) -> Self;

    fn recipe_material(&self) -> Result<Option<ProjectionRecipeMaterial>, CollectionError>;

    fn validate(&self) -> Result<(), CollectionError>;
}

impl CollectionItemExt for CollectionItem {
    fn with_projection_recipe(self, material: ProjectionRecipeMaterial) -> Self {
        let text = serde_json::to_string(&material).expect("recipe material serializes");
        let recipe = RecipeJson::from_text(text).expect("serialized material is JSON");
        self.with_projection_recipe_json(recipe)
    }

    fn recipe_material(&self) -> Result<Option<ProjectionRecipeMaterial>, CollectionError> {
        self.projection_recipe
            .as_ref()
            .map(|recipe| serde_json::from_str(recipe.get()).map_err(CollectionError::Malformed))
            .transpose()
    }

    fn validate(&self) -> Result<(), CollectionError> {
        self.validate_with(&ScenomiseRecipes)
    }
}

pub(crate) fn for_store_file(item: &CollectionItem) -> Result<CollectionItem, CollectionError> {
    let mut stored = item.clone();
    if let Some(material) = item.recipe_material()? {
        let pretty = serde_json::to_string_pretty(&material).map_err(CollectionError::Malformed)?;
        let depth = pretty.replace('\n', "\n      ");
        stored.projection_recipe =
            Some(RecipeJson::from_text(depth).map_err(CollectionError::Malformed)?);
    }
    Ok(stored)
}
