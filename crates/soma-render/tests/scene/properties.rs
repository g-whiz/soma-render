use std::collections::BTreeMap;

use proptest::collection::vec;
use proptest::prelude::{Just, Strategy, any, prop_oneof, proptest};
use soma_render::scene::{
    Change, Changes, Instance, InstanceId, Material, MaterialId, Object, ObjectId, Scene,
    SceneEdit, Visibility,
};

use crate::common::{instance, material, mesh, object, scene, transform};

#[derive(Clone, Debug)]
enum Step {
    AddMaterial,
    ReplaceMaterial(usize, bool),
    RemoveMaterial(usize),
    AddObject(Option<usize>),
    SetMesh(usize, u8),
    SetMaterials(usize, Option<usize>),
    RemoveObject(usize),
    AddInstance(usize),
    Move(usize, u8),
    Show(usize, bool),
    RemoveInstance(usize),
}

fn step() -> impl Strategy<Value = Step> {
    let pick = 0..12_usize;
    let maybe = proptest::option::of(pick.clone());
    prop_oneof![
        2 => Just(Step::AddMaterial),
        1 => (pick.clone(), any::<bool>()).prop_map(|(a, b)| Step::ReplaceMaterial(a, b)),
        1 => pick.clone().prop_map(Step::RemoveMaterial),
        3 => maybe.clone().prop_map(Step::AddObject),
        1 => (pick.clone(), 0..2_u8).prop_map(|(a, b)| Step::SetMesh(a, b)),
        1 => (pick.clone(), maybe).prop_map(|(a, b)| Step::SetMaterials(a, b)),
        1 => pick.clone().prop_map(Step::RemoveObject),
        4 => pick.clone().prop_map(Step::AddInstance),
        2 => (pick.clone(), 0..2_u8).prop_map(|(a, b)| Step::Move(a, b)),
        2 => (pick.clone(), any::<bool>()).prop_map(|(a, b)| Step::Show(a, b)),
        2 => pick.prop_map(Step::RemoveInstance),
    ]
}

#[derive(Clone, Debug, Default, PartialEq)]
struct Content {
    materials: BTreeMap<MaterialId, Material>,
    objects: BTreeMap<ObjectId, Object>,
    instances: BTreeMap<InstanceId, Instance>,
}

impl Content {
    fn of(scene: &Scene) -> Self {
        Self {
            materials: scene.materials().map(|(id, m)| (id, m.clone())).collect(),
            objects: scene.objects().map(|(id, o)| (id, o.clone())).collect(),
            instances: scene.instances().map(|(id, i)| (id, i.clone())).collect(),
        }
    }

    fn is_consistent(&self) -> bool {
        self.objects.values().all(|object| {
            let mut used = object.materials.iter().flatten();
            object.materials.len() == 1 && used.all(|id| self.materials.contains_key(id))
        }) && self
            .instances
            .values()
            .all(|instance| self.objects.contains_key(&instance.object))
    }

    fn follow(&mut self, changes: &Changes, scene: &Scene) {
        for change in changes {
            match change {
                Change::MaterialAdded(id) => {
                    let new = scene.material(id).unwrap().clone();
                    assert_eq!(self.materials.insert(id, new), None);
                }
                Change::MaterialReplaced(id) => {
                    *self.materials.get_mut(&id).unwrap() = scene.material(id).unwrap().clone();
                }
                Change::MaterialRemoved(id) => assert!(self.materials.remove(&id).is_some()),
                Change::ObjectAdded(id) => {
                    let new = scene.object(id).unwrap().clone();
                    assert_eq!(self.objects.insert(id, new), None);
                }
                Change::ObjectMeshReplaced(id) => {
                    self.objects.get_mut(&id).unwrap().mesh =
                        scene.object(id).unwrap().mesh.clone();
                }
                Change::ObjectMaterialsReplaced(id) => {
                    self.objects.get_mut(&id).unwrap().materials =
                        scene.object(id).unwrap().materials.clone();
                }
                Change::ObjectRemoved(id) => assert!(self.objects.remove(&id).is_some()),
                Change::InstanceAdded(id) => {
                    let new = scene.instance(id).unwrap().clone();
                    assert_eq!(self.instances.insert(id, new), None);
                }
                Change::InstanceMoved(id) => {
                    self.instances.get_mut(&id).unwrap().transform =
                        scene.instance(id).unwrap().transform;
                }
                Change::InstanceVisibilityChanged(id) => {
                    self.instances.get_mut(&id).unwrap().visibility =
                        scene.instance(id).unwrap().visibility;
                }
                Change::InstanceRemoved(id) => assert!(self.instances.remove(&id).is_some()),
                other => panic!("unexpected change {other:?}"),
            }
        }
    }
}

#[derive(Default)]
struct Known {
    materials: Vec<MaterialId>,
    objects: Vec<ObjectId>,
    instances: Vec<InstanceId>,
}

fn visibility(is_visible: bool) -> Visibility {
    if is_visible {
        Visibility::Visible
    } else {
        Visibility::Hidden
    }
}

fn run(step: &Step, edit: &mut SceneEdit<'_>, model: &mut Content, known: &mut Known) {
    let used = |index: Option<usize>, known: &Known| {
        vec![index.and_then(|index| known.materials.get(index).copied())]
    };
    match *step {
        Step::AddMaterial => {
            let id = edit.add_material(material("0")).unwrap();
            known.materials.push(id);
            model.materials.insert(id, material("0"));
        }
        Step::ReplaceMaterial(index, is_new) => {
            let Some(&id) = known.materials.get(index) else {
                return;
            };
            let new = material(if is_new { "1" } else { "0" });
            let result = edit.replace_material(id, new.clone());
            assert_eq!(result.is_ok(), model.materials.contains_key(&id));
            model.materials.entry(id).and_modify(|old| *old = new);
        }
        Step::RemoveMaterial(index) => {
            let Some(&id) = known.materials.get(index) else {
                return;
            };
            let result = edit.remove_material(id);
            assert_eq!(result.is_ok(), model.materials.remove(&id).is_some());
        }
        Step::AddObject(index) => {
            let new = object(used(index, known));
            let id = edit.add_object(new.clone()).unwrap();
            known.objects.push(id);
            model.objects.insert(id, new);
        }
        Step::SetMesh(index, height) => {
            let Some(&id) = known.objects.get(index) else {
                return;
            };
            let new = mesh(1, height.into());
            let result = edit.set_object_mesh(id, new.clone());
            assert_eq!(result.is_ok(), model.objects.contains_key(&id));
            model.objects.entry(id).and_modify(|old| old.mesh = new);
        }
        Step::SetMaterials(index, material) => {
            let Some(&id) = known.objects.get(index) else {
                return;
            };
            let new = used(material, known);
            let result = edit.set_object_materials(id, new.clone());
            assert_eq!(result.is_ok(), model.objects.contains_key(&id));
            model
                .objects
                .entry(id)
                .and_modify(|old| old.materials = new);
        }
        Step::RemoveObject(index) => {
            let Some(&id) = known.objects.get(index) else {
                return;
            };
            let result = edit.remove_object(id);
            assert_eq!(result.is_ok(), model.objects.remove(&id).is_some());
        }
        Step::AddInstance(index) => {
            let Some(&object) = known.objects.get(index) else {
                return;
            };
            let id = edit.add_instance(instance(object)).unwrap();
            known.instances.push(id);
            model.instances.insert(id, instance(object));
        }
        Step::Move(index, offset) => {
            let Some(&id) = known.instances.get(index) else {
                return;
            };
            let new = transform(offset.into());
            let result = edit.set_instance_transform(id, new);
            assert_eq!(result.is_ok(), model.instances.contains_key(&id));
            model
                .instances
                .entry(id)
                .and_modify(|old| old.transform = new);
        }
        Step::Show(index, is_visible) => {
            let Some(&id) = known.instances.get(index) else {
                return;
            };
            let new = visibility(is_visible);
            let result = edit.set_instance_visibility(id, new);
            assert_eq!(result.is_ok(), model.instances.contains_key(&id));
            model
                .instances
                .entry(id)
                .and_modify(|old| old.visibility = new);
        }
        Step::RemoveInstance(index) => {
            let Some(&id) = known.instances.get(index) else {
                return;
            };
            let result = edit.remove_instance(id);
            assert_eq!(result.is_ok(), model.instances.remove(&id).is_some());
        }
    }
}

proptest! {
    #[test]
    fn commit_matches_a_simple_model(edits in vec((vec(step(), 0..8), any::<bool>()), 1..12)) {
        let mut scene = scene();
        let mut committed = Content::default();
        let mut follower = Content::default();
        let mut known = Known::default();
        for (steps, commits) in edits {
            let revision = scene.revision();
            let mut expected = committed.clone();
            let mut edit = scene.edit();
            for step in &steps {
                run(step, &mut edit, &mut expected, &mut known);
            }
            if commits {
                if let Ok(changes) = edit.commit() {
                        assert!(expected.is_consistent());
                        assert_eq!(changes.from(), revision);
                        assert_eq!(changes.to(), scene.revision());
                        assert_eq!(changes.iter().len() == 0, committed == expected);
                        assert_eq!(changes.to() == revision, committed == expected);
                        follower.follow(&changes, &scene);
                        committed = expected;
                } else {
                        assert!(!expected.is_consistent());
                        assert_eq!(scene.revision(), revision);
                }
            } else {
                drop(edit);
                assert_eq!(scene.revision(), revision);
            }
            assert_eq!(Content::of(&scene), committed);
            assert_eq!(follower, committed);
        }
    }
}
