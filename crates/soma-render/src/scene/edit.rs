use std::fmt;

use super::staged::{Staged, Target, replace_if_different};
use super::{
    Camera, CameraId, Change, Changes, Instance, InstanceId, Light, LightId, Material, MaterialId,
    Mesh, Object, ObjectId, Scene, SceneMetadata, Transform, Visibility,
};
use crate::{Error, ErrorKind, Result};

/// A set of changes to a [`Scene`] that is applied as a whole.
///
/// [`Scene::edit`] starts an edit, and [`SceneEdit::commit`] applies it. An edit
/// that is dropped changes nothing, except that the scene does not assign its
/// identifiers again.
///
/// When a method other than [`SceneEdit::commit`] returns an error, the edit is
/// as it was before the call and can still be used. A caller can therefore skip
/// one invalid item and keep the rest.
///
/// # Examples
///
/// ```
/// use soma_render::math::Affine3;
/// use soma_render::scene::{InstanceId, Scene, Transform};
/// use soma_render::Result;
///
/// fn raise(scene: &mut Scene, instance: InstanceId, height: f64) -> Result<()> {
///     let matrix = Affine3 { translation: [0.0, height, 0.0], ..Affine3::IDENTITY };
///     let mut edit = scene.edit();
///     edit.set_instance_transform(instance, Transform::new(matrix)?)?;
///     edit.commit()?;
///     Ok(())
/// }
/// ```
#[must_use = "an edit changes nothing until it is committed"]
pub struct SceneEdit<'a> {
    scene: &'a mut Scene,
    metadata: Option<SceneMetadata>,
    objects: Staged<Object>,
    instances: Staged<Instance>,
    materials: Staged<Material>,
    lights: Staged<Light>,
    cameras: Staged<Camera>,
}

impl<'a> SceneEdit<'a> {
    pub(super) fn new(scene: &'a mut Scene) -> Self {
        Self {
            metadata: None,
            objects: Staged::new(&scene.objects),
            instances: Staged::new(&scene.instances),
            materials: Staged::new(&scene.materials),
            lights: Staged::new(&scene.lights),
            cameras: Staged::new(&scene.cameras),
            scene,
        }
    }
}

impl SceneEdit<'_> {
    /// Adds an object.
    ///
    /// The object appears in the image once an instance places it. Whether its
    /// materials exist and fit its mesh is checked by [`SceneEdit::commit`].
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::TooLarge`] when the scene has assigned every object
    /// identifier.
    pub fn add_object(&mut self, object: Object) -> Result<ObjectId> {
        self.objects.add(&mut self.scene.objects, object)
    }

    /// Replaces the mesh of an object.
    ///
    /// Whether the materials of the object fit the new mesh is checked by
    /// [`SceneEdit::commit`], so set the materials in the same edit when the
    /// number of material slots differs.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::UnknownIdentifier`] when the object does not exist
    /// or the edit has removed it.
    pub fn set_object_mesh(&mut self, id: ObjectId, mesh: Mesh) -> Result<()> {
        match self.objects.target(&self.scene.objects, id)? {
            Target::Added(object) => object.mesh = mesh,
            Target::Existing(patch) => patch.mesh = Some(mesh),
        }
        Ok(())
    }

    /// Replaces the materials of an object.
    ///
    /// Whether the materials exist and fit the mesh is checked by
    /// [`SceneEdit::commit`].
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::UnknownIdentifier`] when the object does not exist
    /// or the edit has removed it.
    pub fn set_object_materials(
        &mut self,
        id: ObjectId,
        materials: Vec<Option<MaterialId>>,
    ) -> Result<()> {
        match self.objects.target(&self.scene.objects, id)? {
            Target::Added(object) => object.materials = materials,
            Target::Existing(patch) => patch.materials = Some(materials),
        }
        Ok(())
    }

    /// Removes an object.
    ///
    /// Remove the instances of the object in the same edit, or
    /// [`SceneEdit::commit`] returns an error.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::UnknownIdentifier`] when the object does not exist
    /// or the edit has removed it.
    pub fn remove_object(&mut self, id: ObjectId) -> Result<()> {
        self.objects.remove(&self.scene.objects, id)
    }

    /// Adds an instance, which places an object in the world.
    ///
    /// Whether the object exists is checked by [`SceneEdit::commit`].
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::TooLarge`] when the scene has assigned every
    /// instance identifier.
    pub fn add_instance(&mut self, instance: Instance) -> Result<InstanceId> {
        self.instances.add(&mut self.scene.instances, instance)
    }

    /// Moves an instance.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::UnknownIdentifier`] when the instance does not exist
    /// or the edit has removed it.
    pub fn set_instance_transform(&mut self, id: InstanceId, transform: Transform) -> Result<()> {
        match self.instances.target(&self.scene.instances, id)? {
            Target::Added(instance) => instance.transform = transform,
            Target::Existing(patch) => patch.transform = Some(transform),
        }
        Ok(())
    }

    /// Shows or hides an instance.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::UnknownIdentifier`] when the instance does not exist
    /// or the edit has removed it.
    pub fn set_instance_visibility(
        &mut self,
        id: InstanceId,
        visibility: Visibility,
    ) -> Result<()> {
        match self.instances.target(&self.scene.instances, id)? {
            Target::Added(instance) => instance.visibility = visibility,
            Target::Existing(patch) => patch.visibility = Some(visibility),
        }
        Ok(())
    }

    /// Removes an instance.
    ///
    /// The object that it places stays in the scene.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::UnknownIdentifier`] when the instance does not exist
    /// or the edit has removed it.
    pub fn remove_instance(&mut self, id: InstanceId) -> Result<()> {
        self.instances.remove(&self.scene.instances, id)
    }

    /// Adds a material, which objects can then use.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::TooLarge`] when the scene has assigned every
    /// material identifier.
    pub fn add_material(&mut self, material: Material) -> Result<MaterialId> {
        self.materials.add(&mut self.scene.materials, material)
    }

    /// Replaces a material in every object that uses it.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::UnknownIdentifier`] when the material does not exist
    /// or the edit has removed it.
    pub fn replace_material(&mut self, id: MaterialId, material: Material) -> Result<()> {
        match self.materials.target(&self.scene.materials, id)? {
            Target::Added(added) => *added = material,
            Target::Existing(patch) => *patch = Some(material),
        }
        Ok(())
    }

    /// Removes a material.
    ///
    /// Give the objects that use it other materials in the same edit, or
    /// [`SceneEdit::commit`] returns an error.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::UnknownIdentifier`] when the material does not exist
    /// or the edit has removed it.
    pub fn remove_material(&mut self, id: MaterialId) -> Result<()> {
        self.materials.remove(&self.scene.materials, id)
    }

    /// Adds a light.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::InvalidValue`] when a number of the light is not
    /// finite or is outside the range that its field states.
    ///
    /// Returns [`ErrorKind::TooLarge`] when the scene has assigned every light
    /// identifier.
    pub fn add_light(&mut self, light: Light) -> Result<LightId> {
        light.check()?;
        self.lights.add(&mut self.scene.lights, light)
    }

    /// Replaces a light.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::InvalidValue`] when a number of the light is not
    /// finite or is outside the range that its field states.
    ///
    /// Returns [`ErrorKind::UnknownIdentifier`] when the light does not exist or
    /// the edit has removed it.
    pub fn replace_light(&mut self, id: LightId, light: Light) -> Result<()> {
        light.check()?;
        match self.lights.target(&self.scene.lights, id)? {
            Target::Added(added) => *added = light,
            Target::Existing(patch) => *patch = Some(light),
        }
        Ok(())
    }

    /// Removes a light.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::UnknownIdentifier`] when the light does not exist or
    /// the edit has removed it.
    pub fn remove_light(&mut self, id: LightId) -> Result<()> {
        self.lights.remove(&self.scene.lights, id)
    }

    /// Adds a camera.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::InvalidValue`] when a number of the camera is not
    /// finite or is outside the range that its field states.
    ///
    /// Returns [`ErrorKind::TooLarge`] when the scene has assigned every camera
    /// identifier.
    pub fn add_camera(&mut self, camera: Camera) -> Result<CameraId> {
        camera.check()?;
        self.cameras.add(&mut self.scene.cameras, camera)
    }

    /// Replaces a camera.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::InvalidValue`] when a number of the camera is not
    /// finite or is outside the range that its field states.
    ///
    /// Returns [`ErrorKind::UnknownIdentifier`] when the camera does not exist
    /// or the edit has removed it.
    pub fn replace_camera(&mut self, id: CameraId, camera: Camera) -> Result<()> {
        camera.check()?;
        match self.cameras.target(&self.scene.cameras, id)? {
            Target::Added(added) => *added = camera,
            Target::Existing(patch) => *patch = Some(camera),
        }
        Ok(())
    }

    /// Removes a camera.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::UnknownIdentifier`] when the camera does not exist
    /// or the edit has removed it.
    pub fn remove_camera(&mut self, id: CameraId) -> Result<()> {
        self.cameras.remove(&self.scene.cameras, id)
    }

    /// Replaces the metadata of the scene.
    ///
    /// This does not convert the numbers of the scene to the new units or the
    /// new up axis.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::InvalidValue`] when a number of the metadata is not
    /// finite or is outside the range that its field states.
    pub fn set_metadata(&mut self, metadata: SceneMetadata) -> Result<()> {
        metadata.check()?;
        self.metadata = Some(metadata);
        Ok(())
    }

    /// Applies every change of this edit, or none of them when it returns an
    /// error.
    ///
    /// The result holds only net effects. A value that ends up equal to the one
    /// before the edit is no change, and neither is an item that the edit both
    /// added and removed. The crate-level documentation has an example.
    ///
    /// # Errors
    ///
    /// Each error is about the scene as it would be after the edit, so the
    /// order of the calls before the commit does not matter.
    ///
    /// Returns [`ErrorKind::StillReferenced`] when an instance names an object,
    /// or an object names a material, that the edit removes.
    ///
    /// Returns [`ErrorKind::UnknownIdentifier`] when an instance names an
    /// object, or an object names a material, that does not exist for any other
    /// reason.
    ///
    /// Returns [`ErrorKind::MaterialCountMismatch`] when the number of materials
    /// of an object differs from the number of material slots of its mesh.
    pub fn commit(self) -> Result<Changes> {
        self.check_objects()?;
        self.check_instances()?;

        let Self {
            scene,
            metadata,
            objects,
            instances,
            materials,
            lights,
            cameras,
        } = self;
        let mut changes = Vec::new();
        if replace_if_different(&mut scene.metadata, metadata) {
            changes.push(Change::MetadataReplaced);
        }
        materials.apply(&mut scene.materials, &mut changes);
        objects.apply(&mut scene.objects, &mut changes);
        instances.apply(&mut scene.instances, &mut changes);
        lights.apply(&mut scene.lights, &mut changes);
        cameras.apply(&mut scene.cameras, &mut changes);

        let from = scene.revision.clone();
        if !changes.is_empty() {
            scene.revision = from.next();
        }
        Ok(Changes::new(from, scene.revision.clone(), changes))
    }

    fn check_objects(&self) -> Result<()> {
        for (id, object) in self.objects.added() {
            self.check_materials(id, &object.mesh, &object.materials)?;
        }
        for (id, patch) in self.objects.patches() {
            if let Some(object) = self.scene.objects.get(id) {
                let mesh = patch.mesh.as_ref().unwrap_or(&object.mesh);
                let materials = patch.materials.as_ref().unwrap_or(&object.materials);
                self.check_materials(id, mesh, materials)?;
            }
        }
        if self.materials.removes_existing() {
            for (id, object) in self.scene.objects.iter() {
                if !self.objects.changes_existing(id) {
                    self.check_materials(id, &object.mesh, &object.materials)?;
                }
            }
        }
        Ok(())
    }

    fn check_materials(
        &self,
        id: ObjectId,
        mesh: &Mesh,
        materials: &[Option<MaterialId>],
    ) -> Result<()> {
        let slot_count = mesh.material_slots().count();
        if u32::try_from(materials.len()) != Ok(slot_count) {
            return Err(Error::new(
                ErrorKind::MaterialCountMismatch,
                "commit scene edit",
                format!(
                    "object {} has {} materials for {slot_count} material slots",
                    id.get(),
                    materials.len()
                ),
            ));
        }
        for &material in materials.iter().flatten() {
            self.materials
                .check_reference(&self.scene.materials, material, || {
                    format!("object {}", id.get())
                })?;
        }
        Ok(())
    }

    fn check_instances(&self) -> Result<()> {
        let check = |id: InstanceId, instance: &Instance| {
            self.objects
                .check_reference(&self.scene.objects, instance.object, || {
                    format!("instance {}", id.get())
                })
        };
        for (id, instance) in self.instances.added() {
            check(id, instance)?;
        }
        if self.objects.removes_existing() {
            for (id, instance) in self.scene.instances.iter() {
                if self.objects.is_removed(instance.object) && !self.instances.is_removed(id) {
                    check(id, instance)?;
                }
            }
        }
        Ok(())
    }
}

impl fmt::Debug for SceneEdit<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SceneEdit")
            .field("scene", &self.scene)
            .finish_non_exhaustive()
    }
}
