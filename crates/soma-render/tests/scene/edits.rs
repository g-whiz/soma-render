use std::sync::Arc;

use soma_render::scene::{
    Change, Changes, InstanceId, MaterialId, ObjectId, Scene, SceneMetadata, Visibility,
};
use soma_render::{ErrorKind, Result};

use crate::common::{camera, instance, light, material, mesh, metadata, object, scene, transform};

fn list(changes: &Changes) -> Vec<Change> {
    changes.iter().collect()
}

fn kind<T>(result: Result<T>) -> Option<ErrorKind> {
    result.err().map(|error| error.kind())
}

fn populated() -> (Scene, MaterialId, ObjectId, InstanceId) {
    let mut scene = scene();
    let mut edit = scene.edit();
    let material_id = edit.add_material(material("a")).unwrap();
    let object_id = edit.add_object(object(vec![Some(material_id)])).unwrap();
    let instance_id = edit.add_instance(instance(object_id)).unwrap();
    edit.commit().unwrap();
    (scene, material_id, object_id, instance_id)
}

#[test]
fn new_rejects_invalid_metadata() {
    let invalid = SceneMetadata {
        metres_per_unit: 0.0,
        ..metadata()
    };
    assert_eq!(kind(Scene::new(invalid)), Some(ErrorKind::InvalidValue));
}

#[test]
fn commit_reports_every_type_of_change_in_order() {
    let mut scene = scene();
    let mut edit = scene.edit();
    let camera_id = edit.add_camera(camera(1.0)).unwrap();
    let light_id = edit.add_light(light(1.0)).unwrap();
    let material_id = edit.add_material(material("a")).unwrap();
    let object_id = edit.add_object(object(vec![Some(material_id)])).unwrap();
    let instance_id = edit.add_instance(instance(object_id)).unwrap();
    let changes = edit.commit().unwrap();
    assert_eq!(
        list(&changes),
        [
            Change::MaterialAdded(material_id),
            Change::ObjectAdded(object_id),
            Change::InstanceAdded(instance_id),
            Change::LightAdded(light_id),
            Change::CameraAdded(camera_id),
        ]
    );

    let mut edit = scene.edit();
    let up = SceneMetadata {
        metres_per_unit: 0.01,
        ..metadata()
    };
    edit.set_metadata(up).unwrap();
    edit.replace_material(material_id, material("b")).unwrap();
    edit.set_object_mesh(object_id, mesh(1, 2.0)).unwrap();
    edit.set_object_materials(object_id, vec![None]).unwrap();
    edit.set_instance_transform(instance_id, transform(3.0))
        .unwrap();
    edit.set_instance_visibility(instance_id, Visibility::Hidden)
        .unwrap();
    edit.replace_light(light_id, light(2.0)).unwrap();
    edit.replace_camera(camera_id, camera(2.0)).unwrap();
    let changes = edit.commit().unwrap();
    assert_eq!(
        list(&changes),
        [
            Change::MetadataReplaced,
            Change::MaterialReplaced(material_id),
            Change::ObjectMeshReplaced(object_id),
            Change::ObjectMaterialsReplaced(object_id),
            Change::InstanceMoved(instance_id),
            Change::InstanceVisibilityChanged(instance_id),
            Change::LightReplaced(light_id),
            Change::CameraReplaced(camera_id),
        ]
    );
    assert_eq!(scene.metadata(), &up);
    assert_eq!(scene.material(material_id), Some(&material("b")));
    assert_eq!(scene.object(object_id).unwrap().mesh, mesh(1, 2.0));
    assert_eq!(scene.object(object_id).unwrap().materials, [None]);
    let moved = scene.instance(instance_id).unwrap();
    assert_eq!(moved.transform, transform(3.0));
    assert_eq!(moved.visibility, Visibility::Hidden);
    assert_eq!(scene.light(light_id), Some(&light(2.0)));
    assert_eq!(scene.camera(camera_id), Some(&camera(2.0)));

    let mut edit = scene.edit();
    edit.remove_camera(camera_id).unwrap();
    edit.remove_light(light_id).unwrap();
    edit.remove_material(material_id).unwrap();
    edit.remove_object(object_id).unwrap();
    edit.remove_instance(instance_id).unwrap();
    let changes = edit.commit().unwrap();
    assert_eq!(
        list(&changes),
        [
            Change::MaterialRemoved(material_id),
            Change::ObjectRemoved(object_id),
            Change::InstanceRemoved(instance_id),
            Change::LightRemoved(light_id),
            Change::CameraRemoved(camera_id),
        ]
    );
    assert!(scene.materials().next().is_none());
    assert!(scene.objects().next().is_none());
    assert!(scene.instances().next().is_none());
    assert!(scene.lights().next().is_none());
    assert!(scene.cameras().next().is_none());
}

#[test]
fn commit_reports_only_net_changes() {
    let (mut scene, _, object_id, instance_id) = populated();
    let before = scene.revision();

    let mut edit = scene.edit();
    let temporary = edit.add_instance(instance(object_id)).unwrap();
    edit.set_instance_visibility(temporary, Visibility::Hidden)
        .unwrap();
    edit.remove_instance(temporary).unwrap();
    edit.set_instance_transform(instance_id, transform(5.0))
        .unwrap();
    edit.set_instance_transform(instance_id, transform(0.0))
        .unwrap();
    edit.set_object_mesh(object_id, mesh(1, 0.0)).unwrap();
    edit.set_metadata(metadata()).unwrap();
    let changes = edit.commit().unwrap();
    assert_eq!(list(&changes), []);
    assert_eq!(changes.from(), before);
    assert_eq!(changes.to(), before);
    assert_eq!(scene.revision(), before);

    let mut edit = scene.edit();
    edit.set_instance_transform(instance_id, transform(5.0))
        .unwrap();
    edit.remove_instance(instance_id).unwrap();
    let added = edit.add_instance(instance(object_id)).unwrap();
    edit.set_instance_transform(added, transform(7.0)).unwrap();
    let changes = edit.commit().unwrap();
    assert_eq!(
        list(&changes),
        [
            Change::InstanceRemoved(instance_id),
            Change::InstanceAdded(added)
        ]
    );
    assert_eq!(scene.instance(added).unwrap().transform, transform(7.0));
}

#[test]
fn replacing_an_item_of_the_same_edit_keeps_the_last_value() {
    let mut scene = scene();
    let mut edit = scene.edit();
    let light_id = edit.add_light(light(1.0)).unwrap();
    let camera_id = edit.add_camera(camera(1.0)).unwrap();
    edit.replace_light(light_id, light(2.0)).unwrap();
    edit.replace_camera(camera_id, camera(2.0)).unwrap();
    let changes = edit.commit().unwrap();
    assert_eq!(
        list(&changes),
        [Change::LightAdded(light_id), Change::CameraAdded(camera_id)]
    );
    assert_eq!(scene.light(light_id), Some(&light(2.0)));
    assert_eq!(scene.camera(camera_id), Some(&camera(2.0)));
}

#[test]
fn revisions_follow_the_commits_of_one_scene() {
    let mut scene = scene();
    let start = scene.revision();
    let mut edit = scene.edit();
    edit.add_light(light(1.0)).unwrap();
    let first = edit.commit().unwrap();
    let mut edit = scene.edit();
    edit.add_light(light(1.0)).unwrap();
    let second = edit.commit().unwrap();

    assert_eq!(first.from(), start);
    assert_ne!(first.to(), start);
    assert_eq!(second.from(), first.to());
    assert_ne!(second.to(), start);
    assert_eq!(scene.revision(), second.to());
}

#[test]
fn revisions_of_different_scenes_are_never_equal() {
    assert_ne!(scene().revision(), scene().revision());
    let (original, ..) = populated();
    let clone = original.clone();
    assert_ne!(clone.revision(), original.revision());
    assert_ne!(clone.clone().revision(), clone.revision());
}

#[test]
fn clone_shares_arrays_and_is_independent() {
    let (original, _, object_id, instance_id) = populated();
    let mut clone = original.clone();
    let points = |scene: &Scene| Arc::clone(scene.object(object_id).unwrap().mesh.points());
    assert!(Arc::ptr_eq(&points(&original), &points(&clone)));

    let mut edit = clone.edit();
    edit.remove_instance(instance_id).unwrap();
    let added = edit.add_instance(instance(object_id)).unwrap();
    edit.commit().unwrap();
    assert_eq!(added.get().get(), 2);
    assert!(clone.instance(instance_id).is_none());
    assert!(original.instance(instance_id).is_some());
    assert!(original.instance(added).is_none());
}

#[test]
fn identifiers_count_up_and_are_never_reused() {
    let mut scene = scene();
    let mut edit = scene.edit();
    let first = edit.add_light(light(1.0)).unwrap();
    assert_eq!(edit.add_camera(camera(1.0)).unwrap().get().get(), 1);
    edit.commit().unwrap();

    let mut edit = scene.edit();
    edit.remove_light(first).unwrap();
    edit.commit().unwrap();

    let mut dropped = scene.edit();
    let second = dropped.add_light(light(1.0)).unwrap();
    drop(dropped);

    let mut failing = scene.edit();
    let third = failing.add_light(light(1.0)).unwrap();
    failing.add_object(object(vec![None, None])).unwrap();
    let mismatched = failing.add_object(object(vec![None])).unwrap();
    failing
        .set_object_materials(mismatched, Vec::new())
        .unwrap();
    assert_eq!(
        kind(failing.commit()),
        Some(ErrorKind::MaterialCountMismatch)
    );

    let mut edit = scene.edit();
    let fourth = edit.add_light(light(1.0)).unwrap();
    edit.commit().unwrap();
    assert_eq!(
        [first, second, third, fourth].map(|id| id.get().get()),
        [1, 2, 3, 4]
    );
    for stale in [first, second, third] {
        assert_eq!(scene.light(stale), None);
        let mut edit = scene.edit();
        assert_eq!(
            kind(edit.remove_light(stale)),
            Some(ErrorKind::UnknownIdentifier)
        );
    }
    assert_eq!(
        scene.lights().map(|(id, _)| id).collect::<Vec<_>>(),
        [fourth]
    );
}

#[test]
fn methods_reject_unknown_identifiers_at_once() {
    let (mut scene, material_id, object_id, instance_id) = populated();
    let mut edit = scene.edit();
    let light_id = edit.add_light(light(1.0)).unwrap();
    let camera_id = edit.add_camera(camera(1.0)).unwrap();
    edit.commit().unwrap();

    let mut edit = scene.edit();
    edit.remove_material(material_id).unwrap();
    edit.remove_object(object_id).unwrap();
    edit.remove_instance(instance_id).unwrap();
    edit.remove_light(light_id).unwrap();
    edit.remove_camera(camera_id).unwrap();
    let results = [
        edit.replace_material(material_id, material("b")),
        edit.remove_material(material_id),
        edit.set_object_mesh(object_id, mesh(1, 0.0)),
        edit.set_object_materials(object_id, vec![None]),
        edit.remove_object(object_id),
        edit.set_instance_transform(instance_id, transform(1.0)),
        edit.set_instance_visibility(instance_id, Visibility::Hidden),
        edit.remove_instance(instance_id),
        edit.replace_light(light_id, light(1.0)),
        edit.remove_light(light_id),
        edit.replace_camera(camera_id, camera(1.0)),
        edit.remove_camera(camera_id),
    ];
    for (index, result) in results.into_iter().enumerate() {
        assert_eq!(
            kind(result),
            Some(ErrorKind::UnknownIdentifier),
            "call {index}"
        );
    }
    assert!(edit.commit().is_ok());
}

#[test]
fn edit_stays_usable_after_an_invalid_item() {
    let mut scene = scene();
    let mut edit = scene.edit();
    let light_id = edit.add_light(light(1.0)).unwrap();
    let camera_id = edit.add_camera(camera(1.0)).unwrap();
    let invalid = SceneMetadata {
        time_codes_per_second: f64::NAN,
        ..metadata()
    };
    let expected = Some(ErrorKind::InvalidValue);
    assert_eq!(kind(edit.add_light(light(-1.0))), expected);
    assert_eq!(kind(edit.replace_light(light_id, light(-1.0))), expected);
    assert_eq!(kind(edit.add_camera(camera(0.0))), expected);
    assert_eq!(kind(edit.replace_camera(camera_id, camera(0.0))), expected);
    assert_eq!(kind(edit.set_metadata(invalid)), expected);

    let changes = edit.commit().unwrap();
    assert_eq!(
        list(&changes),
        [Change::LightAdded(light_id), Change::CameraAdded(camera_id)]
    );
    assert_eq!(scene.light(light_id), Some(&light(1.0)));
    assert_eq!(scene.camera(camera_id), Some(&camera(1.0)));
}

#[test]
fn commit_rejects_removal_of_items_in_use() {
    let (mut scene, material_id, object_id, instance_id) = populated();
    let expected = Some(ErrorKind::StillReferenced);

    let mut edit = scene.edit();
    edit.remove_object(object_id).unwrap();
    assert_eq!(kind(edit.commit()), expected);

    let mut edit = scene.edit();
    edit.remove_material(material_id).unwrap();
    assert_eq!(kind(edit.commit()), expected);

    let mut edit = scene.edit();
    edit.set_object_mesh(object_id, mesh(1, 1.0)).unwrap();
    edit.remove_material(material_id).unwrap();
    assert_eq!(kind(edit.commit()), expected);

    assert!(scene.object(object_id).is_some());
    let mut edit = scene.edit();
    edit.remove_material(material_id).unwrap();
    edit.remove_object(object_id).unwrap();
    edit.remove_instance(instance_id).unwrap();
    assert!(edit.commit().is_ok());
}

#[test]
fn commit_ignores_the_order_of_additions_and_removals() {
    let (mut scene, material_id, object_id, instance_id) = populated();
    for removes_first in [true, false] {
        let mut edit = scene.edit();
        edit.remove_instance(instance_id).unwrap();
        if removes_first {
            edit.remove_object(object_id).unwrap();
        }
        edit.add_instance(instance(object_id)).unwrap();
        if !removes_first {
            edit.remove_object(object_id).unwrap();
        }
        assert_eq!(kind(edit.commit()), Some(ErrorKind::StillReferenced));

        let mut edit = scene.edit();
        edit.set_object_materials(object_id, vec![None]).unwrap();
        if removes_first {
            edit.remove_material(material_id).unwrap();
        }
        edit.add_object(object(vec![Some(material_id)])).unwrap();
        if !removes_first {
            edit.remove_material(material_id).unwrap();
        }
        assert_eq!(kind(edit.commit()), Some(ErrorKind::StillReferenced));
    }

    let mut edit = scene.edit();
    let temporary = edit.add_object(object(vec![None])).unwrap();
    edit.add_instance(instance(temporary)).unwrap();
    edit.remove_object(temporary).unwrap();
    assert_eq!(kind(edit.commit()), Some(ErrorKind::StillReferenced));
}

#[test]
fn commit_rejects_references_to_unknown_items() {
    let (mut scene, material_id, object_id, instance_id) = populated();
    let expected = Some(ErrorKind::UnknownIdentifier);
    let mut dropped = scene.edit();
    let never_committed = dropped.add_object(object(vec![None])).unwrap();
    drop(dropped);

    let mut edit = scene.edit();
    edit.add_instance(instance(never_committed)).unwrap();
    assert_eq!(kind(edit.commit()), expected);

    let mut edit = scene.edit();
    edit.set_object_materials(object_id, vec![None]).unwrap();
    edit.remove_material(material_id).unwrap();
    edit.commit().unwrap();
    let mut edit = scene.edit();
    edit.set_object_materials(object_id, vec![Some(material_id)])
        .unwrap();
    assert_eq!(kind(edit.commit()), expected);

    let mut edit = scene.edit();
    edit.remove_instance(instance_id).unwrap();
    edit.remove_object(object_id).unwrap();
    edit.commit().unwrap();
    let mut edit = scene.edit();
    edit.add_instance(instance(object_id)).unwrap();
    assert_eq!(kind(edit.commit()), expected);
}

#[test]
fn commit_checks_the_number_of_materials() {
    let (mut scene, _, object_id, _) = populated();
    let expected = Some(ErrorKind::MaterialCountMismatch);

    let mut edit = scene.edit();
    edit.set_object_mesh(object_id, mesh(2, 0.0)).unwrap();
    assert_eq!(kind(edit.commit()), expected);

    let mut edit = scene.edit();
    edit.set_object_materials(object_id, vec![None, None])
        .unwrap();
    assert_eq!(kind(edit.commit()), expected);

    let mut mismatched = object(vec![None]);
    mismatched.materials.clear();
    let mut edit = scene.edit();
    edit.add_object(mismatched).unwrap();
    assert_eq!(kind(edit.commit()), expected);

    let mut edit = scene.edit();
    edit.set_object_mesh(object_id, mesh(2, 0.0)).unwrap();
    edit.set_object_materials(object_id, vec![None, None])
        .unwrap();
    assert!(edit.commit().is_ok());
}
