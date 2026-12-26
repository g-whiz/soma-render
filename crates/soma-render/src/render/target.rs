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
    /// The size of the image. The default is that of [`FilmSettings`].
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

/// The size of the image that a [`RenderTarget`] asks for.
///
/// The default is 1280 by 720 pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub struct FilmSettings {
    /// The width and the height of the image in pixels.
    pub resolution: [NonZeroU32; 2],
}

impl FilmSettings {
    pub(super) fn pixel_count(self) -> Result<u32> {
        let [width, height] = self.resolution.map(NonZeroU32::get);
        let count = width
            .checked_mul(height)
            .filter(|&count| u32::try_from(u64::from(count) * PIXEL_BYTES).is_ok());
        match count {
            Some(count) if width.max(height) <= LARGEST_SIDE => Ok(count),
            _ => Err(invalid(self.oversized())),
        }
    }

    pub(super) fn oversized(self) -> String {
        let [width, height] = self.resolution;
        format!("the GPU cannot hold an image of {width} by {height} pixels")
    }
}

impl Default for FilmSettings {
    fn default() -> Self {
        Self {
            resolution: DEFAULT_RESOLUTION,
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
    /// assert_eq!(names, ["depth", "normal-geometric"]);
    /// ```
    pub const ALL: &[Self] = &[Self::Depth, Self::NormalGeometric];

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
        }
    }

    pub(crate) fn components(self) -> &'static [&'static str] {
        match self {
            Self::Depth => &["Z"],
            Self::NormalGeometric => &["X", "Y", "Z"],
        }
    }

    pub(super) fn shader_value(self) -> u32 {
        match self {
            Self::Depth => 0,
            Self::NormalGeometric => 1,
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

    use super::{Channel, FilmSettings, LARGEST_SIDE, RenderTarget};
    use crate::ErrorKind;
    use crate::render::testing::{camera, scene};

    fn film(width: u32, height: u32) -> FilmSettings {
        FilmSettings {
            resolution: [width, height].map(|side| NonZeroU32::new(side).unwrap()),
        }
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
