use std::collections::HashSet;

use openusd::sdf::Path;
use openusd::usd::Prim;
use openusd_schemas::geom::Interpolation;
use openusd_schemas::skel::{BindingAPI, Skeleton};

use crate::diagnostic::DiagnosticKind;
use crate::problem::Attempt;
use crate::time::has_value;
use crate::walk::{Reader, path_in_prototype};

#[derive(Default)]
pub(crate) struct SkinnedPrims(HashSet<Path>);

#[derive(Clone, Copy, Default)]
pub(crate) struct SkinBinding {
    skeleton_is_valid: Option<bool>,
    has_weights: bool,
    indices_are_constant: Option<bool>,
}

impl SkinBinding {
    pub(crate) fn at(mut self, prim: &Prim) -> Attempt<Self> {
        let Some(binding) = BindingAPI::from_prim(prim.clone())? else {
            return Ok(self);
        };
        self.has_weights |= has_value(&binding.joint_weights_attr())?;
        if has_value(&binding.joint_indices_attr())? {
            let interpolation = binding.joint_indices_primvar().interpolation()?;
            self.indices_are_constant = Some(interpolation == Interpolation::Constant);
        }
        self.skeleton_is_valid = binds_skeleton(&binding)?.or(self.skeleton_is_valid);
        Ok(self)
    }

    fn influences(self, prim: &Prim) -> Attempt<bool> {
        if self.skeleton_is_valid != Some(true) {
            return Ok(false);
        }
        let is_mesh = prim.is_a("Mesh")?;
        let has_indices = self
            .indices_are_constant
            .is_some_and(|is_constant| is_mesh || is_constant);
        if self.has_weights && has_indices {
            return Ok(true);
        }
        match BindingAPI::from_prim(prim.clone())? {
            Some(binding) if is_mesh => Ok(has_value(&binding.blend_shapes_attr())?
                && binding.blend_shape_targets_rel().has_authored_targets()?),
            _ => Ok(false),
        }
    }
}

impl Reader<'_> {
    pub(crate) fn warn_about_skinning(&mut self, prim: &Prim, binding: SkinBinding) -> Attempt<()> {
        let key = path_in_prototype(prim)?;
        if self.meshes.is_left_out(&key)
            || self.skinned.0.contains(&key)
            || !binding.influences(prim)?
        {
            return Ok(());
        }
        self.skinned.0.insert(key);
        let message = "the skeleton and the blend shapes of the prim are ignored, because skinning is not supported";
        self.report(prim.path(), DiagnosticKind::Unsupported, message);
        Ok(())
    }
}

fn binds_skeleton(binding: &BindingAPI) -> Attempt<Option<bool>> {
    let relationship = binding.skeleton_rel();
    if !relationship.has_authored_targets()? {
        return Ok(None);
    }
    let Some(target) = relationship.forwarded_targets()?.into_iter().next() else {
        return Ok(Some(false));
    };
    let target = relationship.stage().prim(target)?;
    Ok(Some(
        target.is_valid()? && Skeleton::from_prim(target)?.is_some(),
    ))
}
