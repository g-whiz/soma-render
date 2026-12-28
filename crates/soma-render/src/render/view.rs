use super::color::ColorMode;
use super::target::{Channel, invalid};
use crate::Result;
use crate::math::unit;
use crate::render::grid::round;
use crate::scene::Camera;
use crate::scene::check::is_positive;

const DEFAULT_DEPTH: u32 = 8;
const LARGEST_DEPTH: u32 = 1024;

const STUDIO_LIGHTS: [([f64; 3], f64); 3] = [
    ([-1.0, 1.5, 2.0], 0.7),
    ([1.5, 0.2, 1.5], 0.3),
    ([0.0, -1.0, 1.0], 0.2),
];

/// The program on the GPU that computes the image.
///
/// The default is [`Kernel::Debug`] with the default of its settings.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub enum Kernel {
    /// Shows one property of the scene, without the light that surfaces send to
    /// each other.
    Debug(DebugSettings),
    /// Simulates the light that the surfaces and the lights of the scene send
    /// to each other, by following random paths of light from the camera.
    ///
    /// A surface is matte, glossy, a metal, or glass, as the base, the
    /// metalness, the specular inputs, and the transmission inputs of its material
    /// say, and it can emit light. Glass is a closed object whose normals point
    /// outwards, and it counts as a scattering surface where a path enters and
    /// where it leaves. A
    /// material with an opacity or a refractive index (`specular_ior` or `ior`)
    /// below 1 is an error, and so is one with a value outside its range, which
    /// [`check_materials`](super::check_materials) describes.
    PathTracing(PathTracingSettings),
}

impl Kernel {
    /// Returns the short name of the kernel, which is `path` or `debug`.
    ///
    /// An EXR file has this name in its attribute `soma.kernel`.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_render::render::{Kernel, PathTracingSettings};
    ///
    /// assert_eq!(Kernel::from(PathTracingSettings::default()).name(), "path");
    /// ```
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Debug(_) => "debug",
            Self::PathTracing(_) => "path",
        }
    }

    pub(super) fn check(self) -> Result<()> {
        match self {
            Self::Debug(settings) => settings.view.check(),
            Self::PathTracing(settings) => settings.check(),
        }
    }
}

impl Default for Kernel {
    fn default() -> Self {
        Self::Debug(DebugSettings::default())
    }
}

/// The settings of [`Kernel::Debug`].
#[derive(Clone, Copy, Debug, Default, PartialEq)]
#[non_exhaustive]
pub struct DebugSettings {
    /// What the image shows.
    pub view: View,
}

/// The settings of [`Kernel::PathTracing`].
///
/// The default is [`ColorMode::default`] with 8 surfaces.
///
/// # Examples
///
/// ```
/// use soma_render::ErrorKind;
/// use soma_render::render::{ColorMode, PathTracingSettings, RenderTarget};
///
/// # fn example(camera: soma_render::scene::CameraId) -> RenderTarget {
/// let mut settings = PathTracingSettings::default();
/// settings.color = ColorMode::Rgb;
///
/// let mut target = RenderTarget::new(camera);
/// target.kernel = settings.into();
/// # target
/// # }
///
/// let mut settings = PathTracingSettings::default();
/// assert_eq!(settings.max_depth, 8);
/// settings.max_depth = 2000;
/// let error = settings.check().map_err(|error| error.kind());
/// assert_eq!(error, Err(ErrorKind::InvalidRenderTarget));
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub struct PathTracingSettings {
    /// The type that carries the light.
    pub color: ColorMode,
    /// The largest number of surfaces that scatter the light on its way to the
    /// camera, which is at most 1024.
    ///
    /// The image lacks the light of longer paths, so it is darker than it should
    /// be. Bright rooms need a larger number than open scenes. With 0, the image
    /// shows only the lights and the surfaces that emit light.
    pub max_depth: u32,
}

impl PathTracingSettings {
    /// Checks that [`max_depth`](Self::max_depth) is not above the largest one.
    ///
    /// [`Render::new`](crate::render::Render::new) does the same check. Call
    /// this one to find a mistake before the time for reading a scene is spent.
    ///
    /// # Examples
    ///
    /// See the example of [`PathTracingSettings`].
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::InvalidRenderTarget`](crate::ErrorKind::InvalidRenderTarget)
    /// when the depth is above 1024.
    pub fn check(self) -> Result<()> {
        if self.max_depth <= LARGEST_DEPTH {
            return Ok(());
        }
        Err(invalid(format!(
            "the depth {} is more than the limit of {LARGEST_DEPTH}",
            self.max_depth
        )))
    }
}

impl Default for PathTracingSettings {
    fn default() -> Self {
        Self {
            color: ColorMode::default(),
            max_depth: DEFAULT_DEPTH,
        }
    }
}

impl From<PathTracingSettings> for Kernel {
    fn from(settings: PathTracingSettings) -> Self {
        Self::PathTracing(settings)
    }
}

impl From<View> for Kernel {
    fn from(view: View) -> Self {
        Self::Debug(DebugSettings { view })
    }
}

/// What [`Kernel::Debug`] shows.
///
/// Every view but [`View::Channel`] is a colour image for a person to look at.
/// It averages rays at random positions in each pixel, so edges are smooth, and
/// it is black where a ray meets no surface. The default is [`View::Solid`] with
/// [`SolidColoring::Material`].
///
/// # Examples
///
/// This example shows the edges of the triangles without anything else:
///
/// ```
/// use soma_render::render::{RenderTarget, View, WireframeBackground};
///
/// # fn example(camera: soma_render::scene::CameraId) -> RenderTarget {
/// let mut target = RenderTarget::new(camera);
/// target.kernel = View::Wireframe { background: WireframeBackground::None }.into();
/// # target
/// # }
/// ```
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub enum View {
    /// One channel, which the image holds in the same way as a channel of
    /// [`RenderTarget::aovs`](super::RenderTarget::aovs). There is no colour
    /// image, and the render has a single pass.
    Channel(Channel),
    /// The surfaces under three lights that move with the camera, without
    /// shadows. The lights of the scene have no effect.
    Solid {
        /// What gives each surface its colour.
        coloring: SolidColoring,
    },
    /// The edges of the triangles that the renderer made from the polygons of
    /// the meshes.
    ///
    /// A line between two triangles is one pixel wide at every distance. At the
    /// border of a shape, only the half of the line that lies on the surface is
    /// visible.
    Wireframe {
        /// What is behind the lines.
        background: WireframeBackground,
    },
    /// How open the space around each point is, from black for a point that
    /// other surfaces enclose to white for one that nothing is near.
    ///
    /// Random rays leave the point on the side that the camera sees. The value
    /// is the part of them that meets no surface within the distance. Rays along
    /// the direction of [`Channel::NormalShading`] are the most likely ones, with
    /// a probability proportional to the cosine of the angle to that direction.
    Occlusion {
        /// The length of the rays in scene units, which is finite and above
        /// zero. [`None`] is a tenth of the diagonal of a box around the visible
        /// instances. The box has edges along the axes of the world and contains
        /// the box of each mesh.
        distance: Option<f32>,
    },
}

impl Default for View {
    fn default() -> Self {
        Self::Solid {
            coloring: SolidColoring::default(),
        }
    }
}

/// What gives each surface its colour in [`View::Solid`].
///
/// Neighbouring identifiers get clearly different colours. Two identifiers that
/// are far apart can get nearly the same one.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[expect(
    clippy::exhaustive_enums,
    reason = "a front end needs a label for each variant"
)]
pub enum SolidColoring {
    /// A colour for each [`MaterialId`](crate::scene::MaterialId), and
    /// light grey for the default material.
    #[default]
    Material,
    /// A colour for each [`ObjectId`](crate::scene::ObjectId).
    Object,
    /// A colour for each [`InstanceId`](crate::scene::InstanceId).
    Random,
    /// The base colour of the material, with its texture, which is the value of
    /// [`Channel::BaseColor`].
    Texture,
}

/// What is behind the lines of [`View::Wireframe`].
///
/// The default is the solid view with its default colouring.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[expect(
    clippy::exhaustive_enums,
    reason = "a front end needs a label for each variant"
)]
pub enum WireframeBackground {
    /// Nothing, so the lines are white on black.
    None,
    /// The image of [`View::Solid`] with this colouring, in which the lines are a
    /// dark shade of the colour of the surface.
    Solid(SolidColoring),
}

impl Default for WireframeBackground {
    fn default() -> Self {
        Self::Solid(SolidColoring::default())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct ShaderView {
    pub(super) view: u32,
    pub(super) coloring: u32,
}

impl View {
    /// Checks the settings of the view, as
    /// [`Render::new`](crate::render::Render::new) does.
    ///
    /// Call this to report a wrong setting before the scene is read.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_render::render::View;
    ///
    /// let view = |distance| View::Occlusion { distance: Some(distance) };
    /// assert!(view(0.5).check().is_ok());
    /// assert!(view(-0.5).check().is_err());
    /// ```
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::InvalidRenderTarget`](crate::ErrorKind::InvalidRenderTarget)
    /// when the distance of [`View::Occlusion`] is not finite and above zero.
    pub fn check(self) -> Result<()> {
        match self {
            Self::Occlusion {
                distance: Some(distance),
            } if !is_positive(distance) => Err(invalid(format!(
                "the occlusion distance {distance} is not finite and above zero"
            ))),
            Self::Channel(_)
            | Self::Solid { .. }
            | Self::Wireframe { .. }
            | Self::Occlusion { .. } => Ok(()),
        }
    }

    pub(super) fn channel(self) -> Option<Channel> {
        match self {
            Self::Channel(channel) => Some(channel),
            Self::Solid { .. } | Self::Wireframe { .. } | Self::Occlusion { .. } => None,
        }
    }

    pub(super) fn reads_materials(self) -> bool {
        match self {
            Self::Channel(channel) => channel.reads_materials(),
            Self::Solid { coloring }
            | Self::Wireframe {
                background: WireframeBackground::Solid(coloring),
            } => coloring == SolidColoring::Texture,
            Self::Wireframe {
                background: WireframeBackground::None,
            }
            | Self::Occlusion { .. } => false,
        }
    }

    pub(super) fn shader_view(self) -> Option<ShaderView> {
        let (view, coloring) = match self {
            Self::Channel(_) => return None,
            Self::Solid { coloring } => (0, coloring),
            Self::Wireframe {
                background: WireframeBackground::None,
            } => (1, SolidColoring::default()),
            Self::Wireframe {
                background: WireframeBackground::Solid(coloring),
            } => (2, coloring),
            Self::Occlusion { .. } => (3, SolidColoring::default()),
        };
        Some(ShaderView {
            view,
            coloring: coloring.shader_value(),
        })
    }
}

impl SolidColoring {
    fn shader_value(self) -> u32 {
        match self {
            Self::Material => 0,
            Self::Object => 1,
            Self::Random => 2,
            Self::Texture => 3,
        }
    }
}

pub(super) fn studio_lights(camera: &Camera) -> [[f32; 3]; 3] {
    let matrix = camera.transform.matrix();
    let axes = [matrix.x_axis, matrix.y_axis, matrix.z_axis].map(unit);
    STUDIO_LIGHTS.map(|(direction, strength)| {
        let towards_light =
            [0, 1, 2].map(|row| (0..3).map(|axis| axes[axis][row] * direction[axis]).sum());
        unit(towards_light).map(|component| round(component * strength))
    })
}

#[cfg(test)]
mod tests {
    use super::{Kernel, PathTracingSettings, SolidColoring, View, WireframeBackground};
    use crate::ErrorKind;
    use crate::render::Channel;

    #[test]
    fn default_kernel_shows_the_solid_view_colored_by_material() {
        let coloring = SolidColoring::Material;
        assert_eq!(Kernel::default(), View::Solid { coloring }.into());
        assert_eq!(
            WireframeBackground::default(),
            WireframeBackground::Solid(coloring)
        );
    }

    #[test]
    fn check_accepts_every_depth_up_to_the_documented_one() {
        let mut settings = PathTracingSettings::default();
        for max_depth in [0, 1, 1024] {
            settings.max_depth = max_depth;
            settings.check().unwrap();
        }
        settings.max_depth = 1025;
        let error = settings.check().unwrap_err();
        assert_eq!(error.kind(), ErrorKind::InvalidRenderTarget);
    }

    #[test]
    fn check_rejects_a_distance_that_is_not_finite_and_above_zero() {
        let check = |distance| View::Occlusion { distance }.check();
        assert!(check(None).is_ok());
        assert!(check(Some(f32::MIN_POSITIVE)).is_ok());
        for distance in [0.0, -1.0, f32::INFINITY, f32::NAN] {
            let error = check(Some(distance)).unwrap_err();
            assert_eq!(error.kind(), ErrorKind::InvalidRenderTarget, "{distance}");
        }
    }

    #[test]
    fn reads_materials_only_where_the_image_shows_a_parameter_of_a_material() {
        use SolidColoring::{Material, Object, Random, Texture};

        for (coloring, expected) in [
            (Material, false),
            (Object, false),
            (Random, false),
            (Texture, true),
        ] {
            let background = WireframeBackground::Solid(coloring);
            for view in [View::Solid { coloring }, View::Wireframe { background }] {
                assert_eq!(view.reads_materials(), expected, "{view:?}");
            }
        }
        for view in [
            View::Occlusion { distance: None },
            View::Channel(Channel::Material),
            View::Wireframe {
                background: WireframeBackground::None,
            },
        ] {
            assert!(!view.reads_materials(), "{view:?}");
        }
        assert!(View::Channel(Channel::Roughness).reads_materials());
    }
}
