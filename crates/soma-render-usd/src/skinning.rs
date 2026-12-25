use openusd::usd::Prim;
use openusd_schemas::geom::Interpolation;
use openusd_schemas::skel::{BindingAPI, Skeleton, is_skinnable};

use crate::diagnostic::DiagnosticKind;
use crate::problem::Attempt;
use crate::walk::{Reader, path_in_prototype};

impl Reader<'_> {
    pub(crate) fn warn_about_skinning(&mut self, prim: &Prim) -> Attempt<()> {
        let key = path_in_prototype(prim)?;
        let was_left_out = matches!(self.meshes.get(&key), Some(None));
        if was_left_out || self.skinned.contains(&key) || !is_skinned(prim)? {
            return Ok(());
        }
        self.skinned.insert(key);
        let message = "the skeleton and the blend shapes of the prim are ignored, because skinning is not supported";
        self.report(prim, DiagnosticKind::Unsupported, message);
        Ok(())
    }
}

fn is_skinned(prim: &Prim) -> Attempt<bool> {
    if !is_skinnable(prim)? {
        return Ok(false);
    }
    let is_mesh = prim.is_a("Mesh")?;
    let mut has_skeleton = None;
    let mut has_weights = false;
    let mut has_indices = None;
    let mut has_blend_shapes = false;
    for ancestor in prim.ancestors() {
        let is_start = ancestor.path() == prim.path();
        if !ancestor.is_a("Imageable")? || (!is_start && is_skinnable(&ancestor)?) {
            return Ok(false);
        }
        if let Some(binding) = BindingAPI::from_prim(ancestor.clone())? {
            if is_start && is_mesh {
                has_blend_shapes = binding.blend_shapes_attr().has_authored_value()?
                    && binding.blend_shape_targets_rel().has_authored_targets()?;
            }
            has_weights = has_weights || binding.joint_weights_attr().has_authored_value()?;
            if has_indices.is_none() && binding.joint_indices_attr().has_authored_value()? {
                let interpolation = binding.joint_indices_primvar().interpolation()?;
                has_indices = Some(is_mesh || interpolation == Interpolation::Constant);
            }
            if has_skeleton.is_none() {
                has_skeleton = binds_skeleton(&binding)?;
            }
        }
        let is_influenced = has_blend_shapes || (has_weights && has_indices == Some(true));
        if is_influenced && has_skeleton == Some(true) && ancestor.is_a("SkelRoot")? {
            return Ok(true);
        }
    }
    Ok(false)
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
