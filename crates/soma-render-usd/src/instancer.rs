use std::rc::Rc;
use std::sync::Arc;

use openusd::gf::Mat4d;
use openusd::sdf::Path;
use openusd::usd::{Attribute, Prim};
use openusd::vt::Value;
use openusd_schemas::geom::{
    MaskApplication, PointInstancer, PointInstancerSchema as _, ProtoXformInclusion,
};
use soma_render::math::Affine3;

use crate::convert::{affine, integers, optional, present, vec3_array};
use crate::diagnostic::DiagnosticKind;
use crate::limits::{LimitExceeded, count};
use crate::problem::{Attempt, Failure, Problem};
use crate::text::Short;
use crate::time::ReadTime;
use crate::walk::{Placement, Reader, Target, Walk};

pub(crate) struct Expansion {
    instancer: Prim,
    to_space: Affine3,
    prototypes: Vec<Path>,
    prepared: usize,
    copies: Vec<PlacedCopy>,
    to_instancer: Vec<Mat4d>,
}

struct PlacedCopy {
    index: u32,
    prototype: usize,
}

impl Expansion {
    pub(crate) fn path(&self) -> &Path {
        self.instancer.path()
    }
}

#[derive(Default)]
struct Skipped {
    groups: Vec<SkippedCopies>,
}

struct SkippedCopies {
    first: Problem,
    last_copy: u32,
    count: u64,
}

impl Skipped {
    fn note(&mut self, copy: u32, problem: &Problem) {
        let group = self
            .groups
            .iter_mut()
            .find(|group| group.first.kind == problem.kind);
        match group {
            Some(group) if group.last_copy == copy => {}
            Some(group) => {
                group.last_copy = copy;
                group.count += 1;
            }
            None => self.groups.push(SkippedCopies {
                first: problem.clone(),
                last_copy: copy,
                count: 1,
            }),
        }
    }
}

impl Reader<'_> {
    pub(crate) fn unprepared_prototype(
        &mut self,
        expansion: &mut Expansion,
    ) -> Result<Option<Walk>, LimitExceeded> {
        while let Some(path) = expansion.prototypes.get(expansion.prepared) {
            expansion.prepared += 1;
            if self.prototypes.contains_key(path) {
                continue;
            }
            let walk = self.prototype(path);
            if let Some(Some(walk)) = self.settle(&expansion.instancer, walk)? {
                return Ok(Some(walk));
            }
            self.prototypes.insert(path.clone(), Rc::default());
        }
        Ok(None)
    }

    fn prototype(&mut self, path: &Path) -> Attempt<Option<Walk>> {
        let prototype = self.stage.prim(path)?;
        if !prototype.is_valid()? {
            return Err(Failure::invalid(format!(
                "the prototype <{}> does not exist",
                Short(path.as_str())
            )));
        }
        if !prototype.is_active()? {
            return Ok(None);
        }
        self.prototype_walk(prototype).map(Some)
    }

    pub(crate) fn place_copies(
        &mut self,
        expansion: &Expansion,
        target: &mut Target,
    ) -> Result<(), LimitExceeded> {
        let lists: Vec<Rc<[Placement]>> = expansion
            .prototypes
            .iter()
            .map(|path| Rc::clone(&self.prototypes[path]))
            .collect();
        let list = |copy: &PlacedCopy| &*lists[copy.prototype];
        let more = expansion.copies.iter().fold(0_u64, |more, copy| {
            more.saturating_add(count(list(copy).len()).saturating_sub(1))
        });
        match target {
            Target::World => {
                let copies = count(expansion.copies.len());
                self.instances.check(copies.saturating_add(more))?;
            }
            Target::Prototype { placements, .. } => {
                self.prepared_instances.add(more)?;
                let total = expansion.copies.iter().map(|copy| list(copy).len()).sum();
                placements.reserve(total);
            }
        }

        let name: Arc<str> = expansion.path().as_str().into();
        let mut skipped = Skipped::default();
        for (copy, to_instancer) in expansion.copies.iter().zip(&expansion.to_instancer) {
            let to_space = match affine(to_instancer) {
                Ok(to_instancer) => expansion.to_space * to_instancer,
                Err(Failure::Problem(problem)) => {
                    skipped.note(copy.index, &problem);
                    continue;
                }
                Err(Failure::Limit(exceeded)) => return Err(exceeded),
            };
            for placement in list(copy) {
                let to_space = to_space * placement.to_space;
                let drawable = placement.drawable;
                match target {
                    Target::World => match self.emit(drawable, to_space, &name, Some(copy.index)) {
                        Ok(()) => {}
                        Err(Failure::Problem(problem)) => skipped.note(copy.index, &problem),
                        Err(Failure::Limit(exceeded)) => return Err(exceeded),
                    },
                    Target::Prototype { placements, .. } => {
                        placements.push(Placement { drawable, to_space });
                    }
                }
            }
        }
        self.report_skipped(&expansion.instancer, skipped);
        Ok(())
    }

    fn report_skipped(&mut self, prim: &Prim, skipped: Skipped) {
        for SkippedCopies { first, count, .. } in skipped.groups {
            let message = format!(
                "copies are left out, in whole or in part (number of copies: {count}), and the first problem is: {}",
                first.message
            );
            self.report(prim.path(), first.kind, message);
        }
    }

    pub(crate) fn read_point_instancer(
        &mut self,
        prim: &Prim,
        to_space: Affine3,
        target: &Target,
    ) -> Attempt<Expansion> {
        if self.expanding.contains(prim.path()) {
            return Err(Failure::new(
                DiagnosticKind::InstancerCycle,
                "the point instancer contains itself, and the inner copy is left out",
            ));
        }
        self.check_depth(count(self.expanding.len()).saturating_add(1))?;
        let instancer = PointInstancer::from_prim_unchecked(prim.clone());
        let mut expansion = Expansion {
            instancer: prim.clone(),
            to_space,
            prototypes: Vec::new(),
            prepared: 0,
            copies: Vec::new(),
            to_instancer: Vec::new(),
        };
        let indices = instancer.proto_indices_attr();
        let indices = present(&indices, integers(&indices, &self.time)?)?;
        if indices.is_empty() {
            return Ok(expansion);
        }
        let mask = self.copy_mask(&instancer, indices.len())?;
        let kept = match mask.len() {
            0 => indices.len(),
            _ => mask.iter().filter(|&&is_kept| is_kept).count(),
        };
        match target {
            Target::World => {
                self.instances.check(count(kept))?;
            }
            Target::Prototype { .. } => self.prepared_instances.add(count(kept))?,
        }
        let targets = instancer.prototypes_rel().forwarded_targets()?;
        let mut used: Vec<Option<usize>> = vec![None; targets.len()];
        expansion.copies.reserve(kept);
        for (position, index) in indices.iter().enumerate() {
            let Some((path, used)) = usize::try_from(*index)
                .ok()
                .and_then(|index| targets.get(index).zip(used.get_mut(index)))
            else {
                return Err(Failure::invalid(format!(
                    "protoIndices names prototype {index} of {}",
                    targets.len()
                )));
            };
            if mask.get(position) == Some(&false) {
                continue;
            }
            let prototype = *used.get_or_insert_with(|| {
                expansion.prototypes.push(path.clone());
                expansion.prototypes.len() - 1
            });
            expansion.copies.push(PlacedCopy {
                index: u32::try_from(position).map_err(|_error| {
                    Failure::invalid("the number of copies does not fit in 32 bits")
                })?,
                prototype,
            });
        }
        expansion.to_instancer = self.copy_transforms(&instancer, indices.len())?;
        Ok(expansion)
    }

    fn copy_mask(&self, instancer: &PointInstancer, copy_count: usize) -> Attempt<Vec<bool>> {
        let id_count = |value: &Value| match value {
            Value::Int64Vec(ids) => Some(ids.len()),
            _ => None,
        };
        array_length(&instancer.invisible_ids_attr(), &self.time, id_count)?;
        let mask = instancer.mask_at(self.time.code(), None)?;
        if !mask.is_empty() {
            let ids = instancer.ids_attr();
            check_length(&ids, array_length(&ids, &self.time, id_count)?, copy_count)?;
        }
        Ok(mask)
    }

    fn copy_transforms(
        &self,
        instancer: &PointInstancer,
        copy_count: usize,
    ) -> Attempt<Vec<Mat4d>> {
        let (_, orientations) = instancer.uses_orientationsf()?;
        let length = array_length(&orientations, &self.time, |value| match value {
            Value::QuathVec(orientations) => Some(orientations.len()),
            Value::QuatfVec(orientations) => Some(orientations.len()),
            _ => None,
        })?;
        check_length(&orientations, length, copy_count)?;
        let scales = instancer.scales_attr();
        let length = array_length(&scales, &self.time, |value| match value {
            Value::Vec3fVec(scales) => Some(scales.len()),
            _ => None,
        })?;
        check_length(&scales, length, copy_count)?;
        let transforms = instancer.instance_transforms_at(
            self.time.code(),
            self.time.code(),
            ProtoXformInclusion::Exclude,
            MaskApplication::Apply,
        );
        if transforms.is_err() {
            let positions = instancer.positions_attr();
            present(&positions, vec3_array(&positions, &self.time)?)?;
        }
        Ok(transforms?)
    }
}

fn array_length(
    attribute: &Attribute,
    time: &ReadTime,
    length: impl FnOnce(&Value) -> Option<usize>,
) -> Attempt<usize> {
    let length = optional(attribute, time, |value| length(&value))?;
    Ok(length.unwrap_or_default())
}

fn check_length(attribute: &Attribute, length: usize, copy_count: usize) -> Attempt<()> {
    if length == 0 || length == copy_count {
        return Ok(());
    }
    Err(Failure::invalid(format!(
        "{} holds {length} values for {copy_count} copies",
        Short(attribute.name())
    )))
}
