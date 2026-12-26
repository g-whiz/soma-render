use std::fmt;
use std::num::NonZeroU32;

use crate::scene::{Camera, CameraId, Scene};
use crate::{Error, ErrorKind, Result};

const CHECK: &str = "accept the render target";

pub(super) const THREAD_GROUP_SIDE: u32 = 8;
const LARGEST_SIDE: u32 = 65_535 * THREAD_GROUP_SIDE;

const DEFAULT_RESOLUTION: [NonZeroU32; 2] = [
    NonZeroU32::new(1280).expect("internal error: the literal 1280 is not zero"),
    NonZeroU32::new(720).expect("internal error: the literal 720 is not zero"),
];

pub(super) const PIXEL_BYTES: u64 = 16;

/// What [`Render::new`](super::Render::new) renders of a scene.
///
/// Start from [`RenderTarget::new`] and change the fields that differ.
///
/// # Examples
///
/// See the example of [`Render`](super::Render).
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct RenderTarget {
    /// The camera of the scene through which the image is seen.
    pub camera: CameraId,
    /// The size of the image and the part to render. The default is that of
    /// [`FilmSettings`].
    pub film: FilmSettings,
    /// The arbitrary output variables (AOVs), which are the channels that the
    /// image holds. The default is empty, and a render needs at least one. A
    /// channel that is named twice is rendered once.
    pub aovs: Vec<Channel>,
}

impl RenderTarget {
    /// Creates a target that sees the scene through `camera`, with the default
    /// of every other field.
    ///
    /// # Examples
    ///
    /// See the example of [`Render`](super::Render).
    #[must_use]
    pub fn new(camera: CameraId) -> Self {
        Self {
            camera,
            film: FilmSettings::default(),
            aovs: Vec::new(),
        }
    }

    pub(super) fn camera_in<'scene>(&self, scene: &'scene Scene) -> Result<&'scene Camera> {
        scene
            .camera(self.camera)
            .ok_or_else(|| invalid("the scene does not have the camera"))
    }

    pub(super) fn channels(&self) -> Result<Vec<Channel>> {
        if self.aovs.is_empty() {
            return Err(invalid("it names no channel to render"));
        }
        let is_requested = |channel: &Channel| self.aovs.contains(channel);
        Ok(Channel::ALL.iter().copied().filter(is_requested).collect())
    }
}

/// The size of the image that a [`RenderTarget`] asks for, and the part of it
/// to render.
///
/// The default is the whole image of 1280 by 720 pixels.
///
/// # Examples
///
/// ```
/// use std::num::NonZeroU32;
///
/// use soma_render::ErrorKind;
/// use soma_render::render::{FilmSettings, Region};
///
/// let mut film = FilmSettings::default();
/// film.region = Some(Region {
///     offset: [640, 360],
///     size: [NonZeroU32::MIN; 2],
/// });
/// film.check()?;
///
/// film.region = Some(Region {
///     offset: [1280, 0],
///     size: [NonZeroU32::MIN; 2],
/// });
/// let error = film.check().map_err(|error| error.kind());
/// assert_eq!(error, Err(ErrorKind::InvalidRenderTarget));
/// # Ok::<(), soma_render::Error>(())
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub struct FilmSettings {
    /// The width and the height of the image in pixels.
    pub resolution: [NonZeroU32; 2],
    /// The part of the image to render, or [`None`] for the whole image.
    ///
    /// Each pixel of a region has the value that it has in the whole image, and
    /// a smaller region needs less memory of the GPU.
    pub region: Option<Region>,
}

/// A rectangle of pixels in an image.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[expect(
    clippy::exhaustive_structs,
    reason = "callers construct this record with a literal, and a rectangle has no other parts"
)]
pub struct Region {
    /// The number of pixels to the left of the rectangle and above it.
    pub offset: [u32; 2],
    /// The width and the height in pixels.
    pub size: [NonZeroU32; 2],
}

impl FilmSettings {
    /// Checks that a GPU can hold the image and that the region lies inside it.
    ///
    /// [`Render::new`](super::Render::new) does the same check. Call this one
    /// to find a mistake before the time for reading a scene is spent.
    ///
    /// # Examples
    ///
    /// See the example of [`FilmSettings`].
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::InvalidRenderTarget`] when a part of the region is
    /// outside the image, or when the image or the region is larger than a GPU
    /// can hold.
    pub fn check(self) -> Result<()> {
        self.pixel_count().map(|_| ())
    }

    pub(super) fn pixel_count(self) -> Result<u32> {
        let [width, height] = self.resolution;
        if width.max(height).get() > LARGEST_SIDE {
            return Err(invalid(oversized("an image", self.resolution)));
        }
        let Region { offset, size } = self.rendered_region();
        let is_inside = |axis: usize| {
            let end = offset[axis].checked_add(size[axis].get());
            end.is_some_and(|end| end <= self.resolution[axis].get())
        };
        if !(is_inside(0) && is_inside(1)) {
            let [region_width, region_height] = size;
            let [left, top] = offset;
            return Err(invalid(format!(
                "the region of {region_width} by {region_height} pixels at {left},{top} is not inside the image of {width} by {height} pixels"
            )));
        }
        size[0]
            .get()
            .checked_mul(size[1].get())
            .filter(|&count| u32::try_from(u64::from(count) * PIXEL_BYTES).is_ok())
            .ok_or_else(|| invalid(self.oversized()))
    }

    pub(super) fn rendered_region(self) -> Region {
        self.region.unwrap_or(Region {
            offset: [0; 2],
            size: self.resolution,
        })
    }

    pub(super) fn oversized(self) -> String {
        let what = if self.region.is_some() {
            "a region"
        } else {
            "an image"
        };
        oversized(what, self.rendered_region().size)
    }
}

fn oversized(what: &str, [width, height]: [NonZeroU32; 2]) -> String {
    format!("the GPU cannot hold {what} of {width} by {height} pixels")
}

impl Default for FilmSettings {
    fn default() -> Self {
        Self {
            resolution: DEFAULT_RESOLUTION,
            region: None,
        }
    }
}

/// One kind of value that a render can store for each pixel.
///
/// A ray through the centre of the pixel finds the nearest surface, and the
/// channel holds a value of that surface.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Channel {
    /// The distance from the camera to the surface in scene units, or positive
    /// infinity where the ray meets no surface.
    Depth,
    /// The direction in which the front of the triangle faces, as a vector of
    /// length 1 in the space of the world, or zeros where the ray meets no
    /// surface.
    ///
    /// The vector points out of the front also where the camera sees the back.
    /// It is zeros too for a triangle that is so narrow that its direction
    /// cannot be computed. There, [`Channel::Depth`] is still finite.
    NormalGeometric,
    /// The normal of the mesh, interpolated between the vertices of the
    /// triangle, as a vector of length 1 in the space of the world, or zeros
    /// where the ray meets no surface.
    ///
    /// It is [`Channel::NormalGeometric`] for a mesh without normals and where
    /// the interpolated normal has the length 0.
    NormalSmooth,
    /// The normal that shading uses, as a vector of length 1 in the space of
    /// the world, or zeros where the ray meets no surface.
    ///
    /// It is [`Channel::NormalSmooth`], turned to the side of the triangle that
    /// the camera sees. Where that vector still points away from the camera, it
    /// is [`Channel::NormalGeometric`], turned to the same side.
    NormalShading,
    /// The normal that shading uses, in a frame whose Z axis is
    /// [`Channel::NormalShading`], or zeros where the ray meets no surface.
    ///
    /// It is the Z axis on every surface, because no material changes the
    /// normal.
    NormalTangent,
    /// The position in the space of the world, or zeros where the ray meets no
    /// surface.
    Position,
    /// The direction along the surface in which the first UV coordinate grows, as
    /// a vector of length 1 in the space of the world, or zeros where the ray
    /// meets no surface.
    ///
    /// UV coordinates are positions in a texture image. The vector is zeros too
    /// for a mesh without them, and for a triangle whose UV coordinates lie on a
    /// line.
    Tangent,
    /// The UV coordinates, which are positions in a texture image, or zeros where
    /// the ray meets no surface or the mesh has none.
    Uv,
    /// The weights of the second and the third vertex of the triangle at the
    /// position that the ray meets, or zeros where it meets no surface. The
    /// weight of the first vertex is the rest up to 1.
    Barycentrics,
    /// The side of the triangle that the camera sees, which is 1 for the front
    /// and 2 for the back, or 0 where the ray meets no surface.
    Facing,
    /// The number of the [`MaterialId`](crate::scene::MaterialId), or 0 where
    /// the ray meets no surface or the surface has the default material.
    Material,
    /// The number of the [`ObjectId`](crate::scene::ObjectId), or 0 where the
    /// ray meets no surface.
    Object,
    /// The number of the [`InstanceId`](crate::scene::InstanceId), or 0 where
    /// the ray meets no surface.
    Instance,
    /// The index of the polygon that the triangle comes from, plus 1, or 0 where
    /// the ray meets no surface.
    ///
    /// [`Mesh::source_faces`](crate::scene::Mesh::source_faces) returns the
    /// indices.
    Primitive,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Values {
    Direction,
    Measurement,
    Identifier,
}

impl Channel {
    /// Every channel.
    ///
    /// Use this to list the channels to a person.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_render::render::Channel;
    ///
    /// let names: Vec<&str> = Channel::ALL.iter().map(|channel| channel.name()).collect();
    /// assert_eq!(names[..3], ["depth", "normal-geometric", "normal-smooth"]);
    /// ```
    pub const ALL: &[Self] = &[
        Self::Depth,
        Self::NormalGeometric,
        Self::NormalSmooth,
        Self::NormalShading,
        Self::NormalTangent,
        Self::Position,
        Self::Tangent,
        Self::Uv,
        Self::Barycentrics,
        Self::Facing,
        Self::Material,
        Self::Object,
        Self::Instance,
        Self::Primitive,
    ];

    /// Returns the name, which is also the name of the layer in an EXR file
    /// from [`write_exr`](crate::output::write_exr).
    ///
    /// # Examples
    ///
    /// See the example of [`Channel::ALL`].
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Depth => "depth",
            Self::NormalGeometric => "normal-geometric",
            Self::NormalSmooth => "normal-smooth",
            Self::NormalShading => "normal-shading",
            Self::NormalTangent => "normal-tangent",
            Self::Position => "position",
            Self::Tangent => "tangent",
            Self::Uv => "uv",
            Self::Barycentrics => "barycentrics",
            Self::Facing => "facing",
            Self::Material => "material",
            Self::Object => "object",
            Self::Instance => "instance",
            Self::Primitive => "primitive",
        }
    }

    pub(crate) fn components(self) -> &'static [&'static str] {
        match self {
            Self::Depth => &["Z"],
            Self::NormalGeometric
            | Self::NormalSmooth
            | Self::NormalShading
            | Self::NormalTangent
            | Self::Position
            | Self::Tangent => &["X", "Y", "Z"],
            Self::Uv | Self::Barycentrics => &["U", "V"],
            Self::Facing | Self::Material | Self::Object | Self::Instance | Self::Primitive => {
                &["id"]
            }
        }
    }

    pub(crate) fn values(self) -> Values {
        match self {
            Self::NormalGeometric
            | Self::NormalSmooth
            | Self::NormalShading
            | Self::NormalTangent
            | Self::Tangent => Values::Direction,
            Self::Depth | Self::Position | Self::Uv | Self::Barycentrics => Values::Measurement,
            Self::Facing | Self::Material | Self::Object | Self::Instance | Self::Primitive => {
                Values::Identifier
            }
        }
    }

    pub(super) fn shader_value(self) -> u32 {
        match self {
            Self::Depth => 0,
            Self::NormalGeometric => 1,
            Self::NormalSmooth => 2,
            Self::NormalShading => 3,
            Self::NormalTangent => 4,
            Self::Position => 5,
            Self::Tangent => 6,
            Self::Uv => 7,
            Self::Barycentrics => 8,
            Self::Facing => 9,
            Self::Material => 10,
            Self::Object => 11,
            Self::Instance => 12,
            Self::Primitive => 13,
        }
    }
}

impl fmt::Display for Channel {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

pub(super) fn invalid(problem: impl Into<String>) -> Error {
    Error::new(ErrorKind::InvalidRenderTarget, CHECK, problem)
}

#[cfg(test)]
mod tests {
    use std::num::NonZeroU32;

    use super::{Channel, FilmSettings, LARGEST_SIDE, Region, RenderTarget};
    use crate::ErrorKind;
    use crate::render::testing::{camera, scene};

    fn film(width: u32, height: u32) -> FilmSettings {
        FilmSettings {
            resolution: sides(width, height),
            region: None,
        }
    }

    fn sides(width: u32, height: u32) -> [NonZeroU32; 2] {
        [width, height].map(|side| NonZeroU32::new(side).unwrap())
    }

    #[test]
    fn default_film_has_the_size_that_the_documentation_gives() {
        assert_eq!(FilmSettings::default(), film(1280, 720));
    }

    #[test]
    fn pixel_count_rejects_an_image_that_no_gpu_can_hold() {
        assert_eq!(film(1280, 720).pixel_count().unwrap(), 921_600);
        assert_eq!(film(LARGEST_SIDE, 1).pixel_count().unwrap(), LARGEST_SIDE);
        assert!(film(16_384, 16_383).pixel_count().is_ok());
        for (width, height) in [
            (16_384, 16_384),
            (65_536, 65_536),
            (u32::MAX, u32::MAX),
            (LARGEST_SIDE + 1, 1),
            (1, LARGEST_SIDE + 1),
        ] {
            let error = film(width, height).pixel_count().unwrap_err();
            assert_eq!(error.kind(), ErrorKind::InvalidRenderTarget);
        }
    }

    #[test]
    fn pixel_count_accepts_only_a_region_inside_the_image() {
        let count = |offset: [u32; 2], width, height| {
            let region = Some(Region {
                offset,
                size: sides(width, height),
            });
            let film = FilmSettings {
                region,
                ..film(40, 30)
            };
            film.pixel_count().map_err(|error| error.to_string())
        };
        assert_eq!(count([0, 0], 40, 30), Ok(1200));
        assert_eq!(count([39, 29], 1, 1), Ok(1));
        assert_eq!(
            count([30, 5], 11, 2).unwrap_err(),
            "cannot accept the render target: the region of 11 by 2 pixels at 30,5 is not inside the image of 40 by 30 pixels"
        );
        for (offset, width, height) in [
            ([5, 29], 1, 2),
            ([40, 0], 1, 1),
            ([u32::MAX, 0], 1, 1),
            ([0, u32::MAX], 1, u32::MAX),
        ] {
            assert!(count(offset, width, height).is_err(), "{offset:?}");
        }
    }

    #[test]
    fn pixel_count_limits_the_memory_of_the_region_and_not_of_the_image() {
        let region = |width, height| FilmSettings {
            region: Some(Region {
                offset: [7, 9],
                size: sides(width, height),
            }),
            ..film(65_536, 65_536)
        };
        assert_eq!(region(100, 50).pixel_count().unwrap(), 5000);
        assert_eq!(
            region(16_384, 16_384).check().unwrap_err().to_string(),
            "cannot accept the render target: the GPU cannot hold a region of 16384 by 16384 pixels"
        );
    }

    #[test]
    fn channels_drops_repetitions_and_rejects_an_empty_list() {
        let (_, id) = scene(&[], camera());
        let mut target = RenderTarget::new(id);
        let error = target.channels().unwrap_err();
        assert_eq!(error.kind(), ErrorKind::InvalidRenderTarget);

        target.aovs = vec![Channel::NormalGeometric, Channel::NormalGeometric];
        assert_eq!(target.channels().unwrap(), [Channel::NormalGeometric]);
    }

    #[test]
    fn camera_in_rejects_a_camera_that_was_removed() {
        let (mut scene, id) = scene(&[], camera());
        let target = RenderTarget::new(id);
        assert_eq!(target.camera_in(&scene).unwrap(), &camera());

        let mut edit = scene.edit();
        edit.remove_camera(id).unwrap();
        edit.commit().unwrap();
        let error = target.camera_in(&scene).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::InvalidRenderTarget);
    }
}
