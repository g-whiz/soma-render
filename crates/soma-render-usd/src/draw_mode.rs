use std::collections::HashSet;

use openusd::sdf::Path;
use openusd::usd::Prim;
use openusd_schemas::geom::{DrawMode, ModelAPI};

use crate::convert::flag;
use crate::diagnostic::{Diagnostic, DiagnosticKind};
use crate::problem::Attempt;
use crate::walk::Reader;

#[derive(Default)]
pub(crate) struct ReplacedModels {
    models: HashSet<Path>,
    first: Option<Path>,
}

impl ReplacedModels {
    pub(crate) fn add(&mut self, model: &Prim) {
        self.models.insert(model.path().clone());
        self.first.get_or_insert_with(|| model.path().clone());
    }
}

impl Reader<'_> {
    pub(crate) fn report_replaced_models(&mut self) {
        let ReplacedModels { models, first } = std::mem::take(&mut self.replaced_models);
        let Some(first) = first else {
            return;
        };
        let message = format!(
            "the draw modes that replace models with cards, bounds, or axes are ignored, and the full geometry is read (number of models: {}, first model: {first})",
            models.len()
        );
        self.diagnostics
            .push(Diagnostic::new(DiagnosticKind::Unsupported, message).at_prim(first.as_str()));
    }
}

pub(crate) fn is_replaced(prim: &Prim) -> Attempt<bool> {
    if prim.kind()?.is_none() || !prim.is_model()? {
        return Ok(false);
    }
    let model = ModelAPI::from_prim_unchecked(prim.clone());
    if model.compute_model_draw_mode(None)? == DrawMode::Default {
        return Ok(false);
    }
    if let Some(model) = ModelAPI::from_prim(prim.clone())? {
        let apply = model.model_apply_draw_mode_attr();
        if apply.has_authored_value()? {
            return flag(&apply, None);
        }
    }
    Ok(prim.is_component()?)
}
