use std::collections::HashSet;

use openusd::sdf::Path;
use openusd::usd::Prim;
use openusd_schemas::geom::{DrawMode, ModelAPI};

use crate::convert::flag;
use crate::diagnostic::DiagnosticKind;
use crate::problem::Attempt;
use crate::text::Short;
use crate::time::ReadTime;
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
            "the draw modes that replace models with cards, bounds, or axes are ignored, and the full geometry is read (number of models: {}, first model: {})",
            models.len(),
            Short(first.as_str())
        );
        self.report(&first, DiagnosticKind::Unsupported, message);
    }
}

pub(crate) struct ModelState {
    pub(crate) draw_mode: DrawMode,
    pub(crate) is_replaced: bool,
}

pub(crate) fn model_state(prim: &Prim, parent: DrawMode, time: &ReadTime) -> Attempt<ModelState> {
    let mut state = ModelState {
        draw_mode: parent,
        is_replaced: false,
    };
    if prim.kind()?.is_some() {
        let model = ModelAPI::from_prim_unchecked(prim.clone());
        let mode = model.model_draw_mode_attr();
        if time.misses_samples(&mode)? && prim.is_model()? {
            time.note_missed_samples(&mode);
        }
        state.draw_mode = model.compute_model_draw_mode(parent)?;
        state.is_replaced =
            state.draw_mode != DrawMode::Default && prim.is_model()? && is_applied(prim, time)?;
    }
    Ok(state)
}

fn is_applied(prim: &Prim, time: &ReadTime) -> Attempt<bool> {
    if let Some(model) = ModelAPI::from_prim(prim.clone())? {
        let apply = model.model_apply_draw_mode_attr();
        if apply.has_authored_value()? {
            return flag(&apply, time);
        }
    }
    Ok(prim.is_component()?)
}
