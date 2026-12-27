use super::target::{Channel, invalid};
use crate::Result;
use crate::math::dot;
use crate::render::grid::round;
use crate::scene::Camera;
use crate::scene::check::is_positive;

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

fn unit(vector: [f64; 3]) -> [f64; 3] {
    let length = dot(vector, vector).sqrt();
    vector.map(|component| component / length)
}

#[cfg(test)]
mod tests {
    use super::{Kernel, SolidColoring, View, WireframeBackground};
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
