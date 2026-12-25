use std::rc::Rc;
use std::sync::Arc;

use openusd::sdf::Path;
use openusd::usd::{Prim, TimeCode};
use openusd_schemas::geom::{
    MaskApplication, PointInstancer, PointInstancerSchema as _, ProtoXformInclusion,
};
use soma_render::math::Affine3;

use crate::convert::{affine, integers};
use crate::diagnostic::DiagnosticKind;
use crate::limits::{LimitExceeded, count};
use crate::problem::{Attempt, Failure, Problem};
use crate::walk::{Placement, Reader, Target, Walk};

pub(crate) struct Expansion {
    instancer: Prim,
    to_space: Affine3,
    prototypes: Vec<Path>,
    prepared: usize,
    copies: Vec<PlacedCopy>,
}

struct PlacedCopy {
    index: u32,
    prototype: usize,
    to_instancer: Attempt<Affine3>,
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

    fn prototype(&self, path: &Path) -> Attempt<Option<Walk>> {
        let prototype = self.stage.prim(path)?;
        if !prototype.is_valid()? {
            return Err(Failure::invalid(format!(
                "the prototype <{path}> does not exist"
            )));
        }
        if !prototype.is_active()? {
            return Ok(None);
        }
        Self::prototype_walk(prototype).map(Some)
    }

    pub(crate) fn place_copies(
        &mut self,
        expansion: &Expansion,
        target: &mut Target,
    ) -> Result<(), LimitExceeded> {
        let lists: Vec<Rc<[Placement]>> = expansion
            .prototypes
            .iter()
            .map(|path| self.prototypes.get(path).map_or_default(Rc::clone))
            .collect();
        let list = |copy: &PlacedCopy| lists.get(copy.prototype).map_or(&[][..], |list| &**list);
        let total = expansion.copies.iter().fold(0_u64, |total, copy| {
            total.saturating_add(count(list(copy).len()))
        });
        match target {
            Target::World => {
                self.instances.check(total)?;
            }
            Target::Prototype { .. } => self.prepared_instances.add(total)?,
        }

        let name: Arc<str> = expansion.path().as_str().into();
        let mut skipped = Skipped::default();
        for copy in &expansion.copies {
            let to_space = match &copy.to_instancer {
                Ok(to_instancer) => expansion.to_space * *to_instancer,
                Err(Failure::Problem(problem)) => {
                    skipped.note(copy.index, problem);
                    continue;
                }
                Err(Failure::Limit(exceeded)) => return Err(*exceeded),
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
            self.report(prim, first.kind, message);
        }
    }

    pub(crate) fn read_point_instancer(
        &mut self,
        prim: &Prim,
        to_space: Affine3,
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
        };
        let indices = integers(&instancer.proto_indices_attr(), self.time)?.unwrap_or_default();
        if indices.is_empty() {
            return Ok(expansion);
        }
        check_array_lengths(&instancer, self.time, indices.len())?;
        let mask = instancer.mask_at(self.time, None)?;
        let matrices = instancer.instance_transforms_at(
            self.time,
            self.time,
            ProtoXformInclusion::Exclude,
            MaskApplication::Ignore,
        )?;
        if matrices.len() != indices.len() {
            return Err(Failure::invalid(format!(
                "there are {} positions for {} copies",
                matrices.len(),
                indices.len()
            )));
        }
        let targets = instancer.prototypes_rel().forwarded_targets()?;
        let mut used: Vec<Option<usize>> = vec![None; targets.len()];
        for (position, (index, matrix)) in indices.iter().zip(&matrices).enumerate() {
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
                to_instancer: affine(matrix),
            });
        }
        Ok(expansion)
    }
}

fn check_array_lengths(
    instancer: &PointInstancer,
    time: Option<TimeCode>,
    copy_count: usize,
) -> Attempt<()> {
    let (_, orientations) = instancer.uses_orientationsf()?;
    for attribute in [orientations, instancer.scales_attr(), instancer.ids_attr()] {
        let Some(value) = crate::convert::value(&attribute, time)? else {
            continue;
        };
        let length = value.array_len().unwrap_or_default();
        if length != 0 && length != copy_count {
            return Err(Failure::invalid(format!(
                "{} holds {length} values for {copy_count} copies",
                attribute.name()
            )));
        }
    }
    Ok(())
}
