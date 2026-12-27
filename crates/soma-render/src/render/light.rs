use std::f64::consts::{FRAC_PI_2, PI};

use slango::{Buffer, Call};

use super::dome::{DomeBuffers, DomeImage, DomeTable, Purpose};
use super::grid::round;
use super::problems::{ProblemList, Short};
use super::spectrum::SpectrumRecord;
use super::upload::{Memory, checked_u32};
use super::{ColorMode, Warning};
use crate::math::{Affine3, cross, dot, scaled, unit};
use crate::scene::{Image, Light, LightShape, Normalization, Scene};
use crate::{Error, ErrorKind, Result};

pub(super) const TRANSLATE: &str = "translate the lights of the scene";

pub(super) const MAX_LIGHTS: usize = 1024;

const SCALE_TOLERANCE: f64 = 1.0e-4;

const SPHERE: f32 = 0.0;
const RECTANGLE: f32 = 1.0;
const DISTANT: f32 = 2.0;
const DOME: f32 = 3.0;

const ELEMENTS: usize = 6;

type Record = [[f32; 4]; ELEMENTS];

pub(super) fn shader_constants() -> String {
    format!(
        "public static const float SPHERE_LIGHT = {SPHERE:?};\npublic static const float RECTANGLE_LIGHT = {RECTANGLE:?};\npublic static const float DOME_LIGHT = {DOME:?};\npublic static const uint LIGHT_ELEMENTS = {ELEMENTS};\n"
    )
}

#[derive(Debug)]
pub(super) struct LightTable {
    pub(super) records: Vec<Record>,
    domes: DomeTable,
}

impl LightTable {
    pub(super) fn new(scene: &Scene, origin: [f64; 3], color: ColorMode) -> Result<Self> {
        let mut table = translate(scene, |_| origin, Purpose::Render)?;
        table.domes.convert(color)?;
        Ok(table)
    }

    pub(super) fn warnings(&self) -> Vec<Warning> {
        self.domes.warnings()
    }

    pub(super) fn dome_byte_count(&self) -> u64 {
        self.domes.byte_count()
    }

    pub(super) fn is_empty(&self) -> bool {
        self.records.is_empty()
    }

    pub(super) fn byte_count(&self) -> u64 {
        u64::from(checked_u32(size_of_val(self.records.as_slice())))
    }

    pub(super) fn upload(&self, memory: &Memory<'_>) -> Result<LightBuffers> {
        Ok(LightBuffers {
            records: memory.geometry(self.records.as_flattened())?,
            count: checked_u32(self.records.len()),
            domes: self.domes.upload(memory)?,
        })
    }
}

pub(super) struct LightBuffers {
    records: Buffer<[f32; 4]>,
    count: u32,
    domes: DomeBuffers,
}

impl LightBuffers {
    pub(super) fn bind<'call>(&'call self, call: &mut Call<'call>) {
        call.bind("inputs.lights.records", &self.records)
            .set("inputs.lights.count", self.count);
        self.domes.bind(call);
    }
}

/// Checks that the renderer supports the lights of a scene, and returns the
/// warnings about them.
///
/// [`Render::warnings`](super::Render::warnings) has the same warnings.
/// Use it to find every unsupported light of a scene without a GPU. It also
/// decodes the images of the dome lights.
/// [`Render::new`](super::Render::new) does the same check when the path tracer
/// renders the image, and it can also reject a light that is too far from the
/// camera. The debug kernel uses no lights.
///
/// # Examples
///
/// ```
/// use soma_render::render::check_lights;
/// # use soma_render::scene::{Scene, SceneMetadata, UpAxis};
/// # let scene = Scene::new(SceneMetadata {
/// #     up_axis: UpAxis::Y,
/// #     metres_per_unit: 1.0,
/// #     time_codes_per_second: 24.0,
/// #     time_range: None,
/// # })?;
///
/// for warning in check_lights(&scene)? {
///     eprintln!("warning: {warning}");
/// }
/// # Ok::<(), soma_render::Error>(())
/// ```
///
/// # Errors
///
/// Returns an [`Error`] of one of these kinds:
///
/// - [`ErrorKind::UnsupportedLight`] when the transform of a sphere makes it an
///   ellipsoid, or when that of a dome with an image stretches the image. A
///   rotation that a file holds with four decimals is accepted, because the
///   squares of the lengths of the axes may differ from their mean by one part
///   in 10,000. The text of the error lists the first 100 such lights and the
///   number of the others.
/// - [`ErrorKind::InvalidImage`] when the image of a dome is not usable. The
///   renderer reads `OpenEXR` and Radiance HDR files of up to 16,384 by 8,192
///   pixels, whose colours are linear Rec. 709 values. It rejects a pixel that
///   is infinite or not a number. Of an `OpenEXR` file, it reads the first part
///   that has the channels `R`, `G`, and `B`. The data window of that part has
///   to equal the display window, and the image cannot be a cube map.
/// - [`ErrorKind::InvalidValue`] when the size or the emission of a light does
///   not fit in an [`f32`].
/// - [`ErrorKind::SceneTooLarge`] when the scene has more than 1,024 lights, or
///   when the images of its domes have more than 268,435,455 pixels together.
pub fn check_lights(scene: &Scene) -> Result<Vec<Warning>> {
    let position = |light: &Light| light.transform.matrix().translation;
    translate(scene, position, Purpose::Check).map(|table| table.warnings())
}

fn translate(
    scene: &Scene,
    origin: impl Fn(&Light) -> [f64; 3],
    purpose: Purpose,
) -> Result<LightTable> {
    let count = scene.lights().count();
    if count > MAX_LIGHTS {
        return Err(Error::new(
            ErrorKind::SceneTooLarge,
            TRANSLATE,
            format!("the scene has {count} lights, and the renderer takes at most {MAX_LIGHTS}"),
        ));
    }
    let mut problems = ProblemList::default();
    let mut lights = Vec::new();
    for (_, light) in scene.lights() {
        match SupportedShape::new(light) {
            Ok(shape) => lights.push((light, shape)),
            Err(problem) => {
                problems.add(format_args!("light {:?}: {problem}", Short(&light.name)));
            }
        }
    }
    problems.check(
        ErrorKind::UnsupportedLight,
        TRANSLATE,
        "the renderer does not support a part of them",
    )?;
    let mut domes = DomeTable::new(purpose);
    let records = lights
        .into_iter()
        .map(|(light, shape)| to_record(light, &shape, origin(light), &mut domes))
        .collect::<Result<_>>()?;
    Ok(LightTable { records, domes })
}

enum SupportedShape<'a> {
    Sphere {
        radius: f64,
    },
    Rectangle {
        edge1: [f64; 3],
        edge2: [f64; 3],
    },
    Distant {
        half_angle: f64,
    },
    Everywhere,
    Dome {
        axes: [[f64; 3]; 3],
        image: &'a Image,
    },
}

struct ShapeRecord {
    kind: f32,
    size: f64,
    first: [f64; 3],
    others: [[f64; 4]; 3],
    brightness: f32,
}

impl ShapeRecord {
    const EVERYWHERE: Self = Self {
        kind: DISTANT,
        size: 1.0,
        first: [1.0, 0.0, 0.0],
        others: [[0.0, 1.0, 0.0, 0.0], [0.0; 4], [0.0; 4]],
        brightness: 1.0,
    };
}

impl<'a> SupportedShape<'a> {
    fn new(light: &'a Light) -> std::result::Result<Self, &'static str> {
        let matrix = light.transform.matrix();
        match &light.shape {
            LightShape::Sphere { .. } if !has_equal_scales(matrix) => {
                Err("the transform makes the sphere an ellipsoid")
            }
            LightShape::Sphere { radius } => Ok(Self::Sphere {
                radius: mean_square_scale(matrix).sqrt() * f64::from(*radius),
            }),
            LightShape::Rect { width, height } => Ok(Self::Rectangle {
                edge1: scaled(matrix.x_axis, f64::from(*width)),
                edge2: scaled(matrix.y_axis, f64::from(*height)),
            }),
            LightShape::Distant { angle_degrees } => Ok(Self::Distant {
                half_angle: 0.5 * f64::from(*angle_degrees).to_radians(),
            }),
            LightShape::Dome { image: None } => Ok(Self::Everywhere),
            LightShape::Dome { image: Some(_) } if !has_equal_scales(matrix) => {
                Err("the transform stretches the image of the dome")
            }
            LightShape::Dome { image: Some(image) } => Ok(Self::Dome {
                axes: perpendicular_axes(matrix),
                image,
            }),
        }
    }

    fn to_record(
        &self,
        light: &Light,
        position: [f64; 3],
        domes: &mut DomeTable,
    ) -> Result<ShapeRecord> {
        let z_axis = light.transform.matrix().z_axis;
        Ok(match *self {
            Self::Sphere { radius } => ShapeRecord {
                kind: SPHERE,
                size: 4.0 * PI * radius * radius,
                first: position,
                others: [[radius, 0.0, 0.0, 0.0], [0.0; 4], [0.0; 4]],
                brightness: 1.0,
            },
            Self::Rectangle { edge1, edge2 } => {
                let across = cross(edge1, edge2);
                let area = dot(across, across).sqrt();
                let is_mirrored = dot(across, z_axis) < 0.0;
                let normal = scaled(unit(across), if is_mirrored { 1.0 } else { -1.0 });
                ShapeRecord {
                    kind: RECTANGLE,
                    size: area,
                    first: position,
                    others: [with(edge1, 0.0), with(edge2, 0.0), with(normal, area)],
                    brightness: 1.0,
                }
            }
            Self::Distant { half_angle } => ShapeRecord {
                kind: DISTANT,
                size: distant_size(half_angle),
                first: [(0.5 * half_angle).sin().powi(2), 0.0, 0.0],
                others: [with(unit(z_axis), 0.0), [0.0; 4], [0.0; 4]],
                brightness: 1.0,
            },
            Self::Everywhere => ShapeRecord::EVERYWHERE,
            Self::Dome { axes, image } => match domes.add(&light.name, image)? {
                DomeImage::Black => ShapeRecord {
                    brightness: 0.0,
                    ..ShapeRecord::EVERYWHERE
                },
                DomeImage::Lit { index, brightness } => ShapeRecord {
                    kind: DOME,
                    size: 1.0,
                    first: [f64::from(index), 0.0, 0.0],
                    others: axes.map(|axis| with(axis, 0.0)),
                    brightness,
                },
            },
        })
    }
}

fn has_equal_scales(matrix: &Affine3) -> bool {
    let [x, y, z] = [matrix.x_axis, matrix.y_axis, matrix.z_axis];
    let square = mean_square_scale(matrix);
    let is_small = |value: f64| value.abs() <= SCALE_TOLERANCE * square;
    [x, y, z]
        .iter()
        .all(|&axis| is_small(dot(axis, axis) - square))
        && [dot(x, y), dot(y, z), dot(z, x)].into_iter().all(is_small)
}

fn perpendicular_axes(matrix: &Affine3) -> [[f64; 3]; 3] {
    let x = unit(matrix.x_axis);
    let along = scaled(x, -dot(matrix.y_axis, x));
    let y = unit([0, 1, 2].map(|axis| matrix.y_axis[axis] + along[axis]));
    let z = cross(x, y);
    let is_mirrored = dot(z, matrix.z_axis) < 0.0;
    [x, y, scaled(z, if is_mirrored { -1.0 } else { 1.0 })]
}

fn mean_square_scale(matrix: &Affine3) -> f64 {
    let axes = [matrix.x_axis, matrix.y_axis, matrix.z_axis];
    axes.into_iter().map(|axis| dot(axis, axis)).sum::<f64>() / 3.0
}

fn with([x, y, z]: [f64; 3], last: f64) -> [f64; 4] {
    [x, y, z, last]
}

fn to_record(
    light: &Light,
    shape: &SupportedShape<'_>,
    origin: [f64; 3],
    domes: &mut DomeTable,
) -> Result<Record> {
    let fail = |problem: &str| failure(light, problem);
    let matrix = light.transform.matrix();
    let position = [0, 1, 2].map(|axis| matrix.translation[axis] - origin[axis]);
    let ShapeRecord {
        kind,
        size,
        first: [x, y, z],
        others,
        brightness,
    } = shape.to_record(light, position, domes)?;
    if !round(size).is_normal() {
        return Err(fail("is too small or too large for single precision"));
    }
    let first = [round(x), round(y), round(z), kind];
    let [second, third, fourth] = others.map(|element| element.map(round));
    let elements = [first, second, third, fourth];
    if !elements.as_flattened().iter().all(|it| it.is_finite()) {
        return Err(fail(
            "is too large or too far from the camera for single precision",
        ));
    }
    let SpectrumRecord { coefficients, rgb } = emission(light, size, brightness)?;
    Ok([first, second, third, fourth, coefficients, rgb])
}

fn emission(light: &Light, size: f64, brightness: f32) -> Result<SpectrumRecord> {
    let emission = &light.emission;
    let mut spectrum = SpectrumRecord::emission(emission.color, emission.temperature_kelvin)
        .map_err(|error| {
            let problem =
                "has a colour or a colour temperature that has no spectrum in single precision";
            failure(light, problem).caused_by(&error)
        })?;
    let factor = f64::from(emission.scale)
        / match emission.normalization {
            Normalization::None => 1.0,
            Normalization::BySize => size,
        };
    let [red, green, blue, _] = &mut spectrum.rgb;
    for value in [red, green, blue, &mut spectrum.coefficients[3]] {
        *value = round(f64::from(*value) * factor);
        if brightness == 0.0 {
            *value = 0.0;
        }
        if !(brightness.max(1.0) * value.max(1.0)).is_finite() {
            return Err(failure(light, "is too bright for single precision"));
        }
    }
    Ok(spectrum)
}

fn failure(light: &Light, problem: &str) -> Error {
    let detail = format!("the light {:?} {problem}", Short(&light.name));
    Error::new(ErrorKind::InvalidValue, TRANSLATE, detail)
}

fn distant_size(half_angle: f64) -> f64 {
    let square = half_angle.sin().powi(2);
    if half_angle == 0.0 {
        1.0
    } else if half_angle <= FRAC_PI_2 {
        PI * square
    } else {
        PI * (2.0 - square)
    }
}

#[cfg(test)]
mod tests {
    use std::f64::consts::{FRAC_PI_2, PI};

    use super::{DISTANT, DOME, LightTable, RECTANGLE, SPHERE, check_lights, distant_size};
    use crate::ErrorKind;
    use crate::math::{Affine3, Rgb, cross, dot, scaled};
    use crate::render::ColorMode;
    use crate::render::testing::{at, camera, scene, sky_image};
    use crate::scene::{Emission, Image, Light, LightShape, Normalization, Scene, Transform};

    const ORANGE: Rgb = Rgb {
        r: 0.75,
        g: 0.5,
        b: 0.125,
    };
    const RECT: LightShape = LightShape::Rect {
        width: 2.0,
        height: 0.5,
    };
    const TURNED: Affine3 = Affine3 {
        x_axis: [0.0, 0.6, 0.8],
        y_axis: [0.0, -0.8, 0.6],
        z_axis: [1.0, 0.0, 0.0],
        translation: [100.0, 20.0, 3.0],
    };

    fn light(shape: LightShape, matrix: Affine3) -> Light {
        Light {
            name: "lamp".into(),
            transform: Transform::new(matrix).unwrap(),
            shape,
            emission: Emission {
                color: ORANGE,
                scale: 8.0,
                temperature_kelvin: None,
                normalization: Normalization::None,
            },
        }
    }

    fn lit(lights: impl IntoIterator<Item = Light>) -> Scene {
        let (mut scene, _) = scene(&[], camera());
        let mut edit = scene.edit();
        for light in lights {
            edit.add_light(light).unwrap();
        }
        edit.commit().unwrap();
        scene
    }

    fn record(light: Light, origin: [f64; 3]) -> [[f32; 4]; 6] {
        LightTable::new(&lit([light]), origin, ColorMode::Rgb)
            .unwrap()
            .records[0]
    }

    fn sized(factor: f64, matrix: &Affine3) -> Affine3 {
        Affine3 {
            x_axis: scaled(matrix.x_axis, factor),
            y_axis: scaled(matrix.y_axis, factor),
            z_axis: scaled(matrix.z_axis, factor),
            translation: matrix.translation,
        }
    }

    #[expect(
        clippy::cast_possible_truncation,
        reason = "the records hold single precision"
    )]
    fn assert_close(found: f32, expected: f64) {
        let expected = expected as f32;
        let error = (found - expected).abs();
        assert!(
            error <= 4.0e-7 * expected.abs(),
            "{found} is not {expected}"
        );
    }

    #[test]
    fn new_places_a_sphere_relative_to_the_camera() {
        let sphere = light(LightShape::Sphere { radius: 2.0 }, sized(3.0, &TURNED));
        let [center, radius, ..] = record(sphere, [99.0, 22.0, 3.0]);
        assert_eq!(center, [1.0, -2.0, 0.0, SPHERE]);
        assert_close(radius[0], 6.0);
    }

    #[test]
    fn new_turns_a_rectangle_to_the_side_of_its_local_minus_z_axis() {
        let sheared = Affine3 {
            y_axis: [0.5, -0.8, 0.6],
            z_axis: [2.0, 0.6, 0.8],
            ..TURNED
        };
        for z_scale in [1.0, -1.0, 0.25, -30.0] {
            for matrix in [TURNED, sheared] {
                let matrix = Affine3 {
                    z_axis: scaled(matrix.z_axis, z_scale),
                    ..matrix
                };
                let [center, x_edge, y_edge, normal, ..] = record(light(RECT, matrix), [0.0; 3]);
                let wide = |it: [f32; 4]| [it[0], it[1], it[2]].map(f64::from);
                assert_eq!(center, [100.0, 20.0, 3.0, RECTANGLE]);
                assert_close(x_edge[2], 1.6);
                assert_close(y_edge[1], -0.4);

                let area = cross(wide(x_edge), wide(y_edge));
                assert_close(normal[3], dot(area, area).sqrt());
                let normal = wide(normal);
                assert!((dot(normal, normal) - 1.0).abs() < 1.0e-6);
                assert!(dot(normal, wide(x_edge)).abs() < 1.0e-6);
                assert!(dot(normal, wide(y_edge)).abs() < 1.0e-6);
                assert!(dot(normal, matrix.z_axis) < 0.0, "{matrix:?}");
            }
        }
    }

    #[test]
    fn new_points_a_distant_light_against_the_way_it_shines() {
        for (angle_degrees, haversine) in [(0.0, 0.0), (120.0, 0.25), (180.0, 0.5), (360.0, 1.0)] {
            let sun = light(LightShape::Distant { angle_degrees }, sized(5.0, &TURNED));
            let [cone, towards, ..] = record(sun, [0.0; 3]);
            assert_close(cone[0], haversine);
            assert_eq!(cone[3], DISTANT);
            assert_eq!(towards, [1.0, 0.0, 0.0, 0.0]);
        }
    }

    #[test]
    fn new_gives_a_dome_without_an_image_the_whole_sky_at_any_scale() {
        let stretched = Affine3 {
            x_axis: [0.0, 6.0, 8.0],
            ..TURNED
        };
        for normalization in [Normalization::None, Normalization::BySize] {
            let mut dome = light(LightShape::Dome { image: None }, stretched);
            dome.emission.normalization = normalization;
            let [cone, .., color] = record(dome, [0.0; 3]);
            assert_eq!(cone, [1.0, 0.0, 0.0, DISTANT]);
            assert_eq!(color, [6.0, 4.0, 1.0, -1.0]);
        }
    }

    #[test]
    fn new_makes_the_axes_of_a_dome_perpendicular_and_keeps_the_mirror() {
        let wide = |it: [f32; 4]| [it[0], it[1], it[2]].map(f64::from);
        for mirror in [1.0, -1.0] {
            let matrix = Affine3 {
                x_axis: [0.0, 3.0 * 0.6001, 3.0 * 0.8],
                y_axis: [0.0, 3.0 * -0.8, 3.0 * 0.6001],
                z_axis: [3.0 * mirror, 0.0, 0.0],
                ..TURNED
            };
            let image = sky_image([2, 1], |_, _| ORANGE);
            let dome = light(LightShape::Dome { image: Some(image) }, matrix);
            let [index, x, y, z, _, color] = record(dome, [0.0; 3]);
            assert_eq!(index, [0.0, 0.0, 0.0, DOME]);
            assert_eq!(color, [6.0, 4.0, 1.0, -1.0]);
            let axes = [x, y, z].map(wide);
            for (row, a) in axes.iter().enumerate() {
                for (column, b) in axes.iter().enumerate() {
                    let expected = if row == column { 1.0 } else { 0.0 };
                    assert!((dot(*a, *b) - expected).abs() < 2.0e-7, "{axes:?}");
                }
            }
            assert!(dot(axes[1], TURNED.y_axis) > 0.999);
            assert_eq!(z[0], if mirror > 0.0 { 1.0 } else { -1.0 });
        }
    }

    #[test]
    fn new_keeps_a_dome_with_a_black_image_black() {
        let image = sky_image([2, 1], |_, _| Rgb::default());
        let dome = light(LightShape::Dome { image: Some(image) }, TURNED);
        let [cone, .., spectrum, color] = record(dome, [0.0; 3]);
        assert_eq!(cone, [1.0, 0.0, 0.0, DISTANT]);
        assert_eq!(spectrum[3], 0.0);
        assert_eq!(color[..3], [0.0; 3]);
    }

    #[test]
    fn check_lights_rejects_a_dome_that_is_too_bright_or_has_no_image_file() {
        let shining = |value: f32, scale: f32| {
            let image = sky_image([1, 1], |_, _| Rgb {
                r: value,
                ..Rgb::default()
            });
            let mut dome = light(LightShape::Dome { image: Some(image) }, TURNED);
            dome.emission.scale = scale;
            check_lights(&lit([dome]))
        };
        shining(1.0e30, 1.0).unwrap();
        shining(1.0e30, 1.0e-20).unwrap();
        for (value, scale) in [(1.0e30, 1.0e10), (f32::MAX, 0.0), (1.0e-10, f32::MAX)] {
            let error = shining(value, scale).unwrap_err();
            assert_eq!(error.kind(), ErrorKind::InvalidValue);
            assert!(error.to_string().contains("is too bright"), "{error}");
        }

        let image = Image {
            name: "sky.png".into(),
            bytes: [1, 2, 3].into(),
        };
        let dome = light(LightShape::Dome { image: Some(image) }, TURNED);
        let error = check_lights(&lit([dome])).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::InvalidImage);
        assert_eq!(
            error.to_string(),
            r#"cannot read the image of a dome light: the image "sky.png" of the light "lamp" is neither an OpenEXR nor a Radiance HDR file"#
        );
    }

    #[test]
    fn distant_size_is_the_integral_of_the_cosine_over_the_cone() {
        const STEPS: u32 = 20_000;
        for degrees in [0.5, 30.0, 89.0, 90.0, 91.0, 135.0, 180.0_f64] {
            let half_angle = degrees.to_radians();
            let step = half_angle / f64::from(STEPS);
            let slice = |index| {
                let angle = (f64::from(index) + 0.5) * step;
                2.0 * PI * angle.sin() * angle.cos().abs() * step
            };
            let integral: f64 = (0..STEPS).map(slice).sum();
            let size = distant_size(half_angle);
            assert!(
                (size - integral).abs() < 1.0e-6 * integral,
                "{degrees}: {size}"
            );
        }
        assert_eq!(distant_size(0.0), 1.0);
        assert!((distant_size(FRAC_PI_2) - PI).abs() < 1.0e-12);
    }

    #[test]
    fn new_divides_the_emission_by_the_size_only_when_the_light_asks() {
        let doubled = sized(2.0, &TURNED);
        for (shape, size) in [
            (LightShape::Sphere { radius: 0.5 }, 4.0 * PI),
            (RECT, 4.0),
            (LightShape::Distant { angle_degrees: 0.0 }, 1.0),
            (
                LightShape::Distant {
                    angle_degrees: 60.0,
                },
                0.25 * PI,
            ),
        ] {
            let plain = light(shape, doubled);
            let mut divided = plain.clone();
            divided.emission.normalization = Normalization::BySize;
            let [.., plain_spectrum, plain_color] = record(plain, [0.0; 3]);
            let [.., spectrum, color] = record(divided, [0.0; 3]);

            assert_eq!(plain_color, [6.0, 4.0, 1.0, -1.0]);
            assert_eq!(plain_spectrum[..3], spectrum[..3]);
            assert_close(spectrum[3], f64::from(plain_spectrum[3]) / size);
            for (found, whole) in color.into_iter().zip([6.0, 4.0, 1.0]) {
                assert_close(found, whole / size);
            }
        }
    }

    #[test]
    fn new_keeps_the_temperature_of_a_light() {
        let mut warm = light(RECT, TURNED);
        warm.emission.temperature_kelvin = Some(2700.0);
        let [.., color] = record(warm, [0.0; 3]);
        assert_eq!(color[3], 2700.0);
        assert!(color[0] > 6.0 && color[2] < 1.0, "{color:?}");
    }

    #[test]
    fn check_lights_lists_the_lights_that_are_not_supported() {
        let sphere = LightShape::Sphere { radius: 1.0 };
        let mirrored = Affine3 {
            z_axis: scaled(TURNED.z_axis, -1.0),
            ..TURNED
        };
        let stretched = Affine3 {
            z_axis: scaled(TURNED.z_axis, 1.001),
            ..TURNED
        };
        let sheared = Affine3 {
            z_axis: [1.0, 0.001, 0.0],
            ..TURNED
        };
        check_lights(&lit([
            light(sphere.clone(), sized(1.0e-3, &mirrored)),
            light(RECT, stretched),
        ]))
        .unwrap();

        let scene = lit([
            light(sphere.clone(), stretched),
            light(sphere.clone(), sheared),
            light(sphere, TURNED),
            light(
                LightShape::Dome {
                    image: Some(Image {
                        name: "sky.exr".into(),
                        bytes: [].into(),
                    }),
                },
                stretched,
            ),
        ]);
        let error = check_lights(&scene).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::UnsupportedLight);
        assert_eq!(
            error.to_string(),
            r#"cannot translate the lights of the scene: the renderer does not support a part of them
  light "lamp": the transform makes the sphere an ellipsoid
  light "lamp": the transform makes the sphere an ellipsoid
  light "lamp": the transform stretches the image of the dome"#
        );
    }

    #[test]
    fn check_lights_accepts_a_rotation_with_four_decimals() {
        let side = 7071.0 / 10_000.0;
        let turned = Affine3 {
            x_axis: [side, side, 0.0],
            y_axis: [-side, side, 0.0],
            z_axis: [0.0, 0.0, 1.0],
            translation: [0.0; 3],
        };
        let sphere = light(LightShape::Sphere { radius: 1.0 }, turned);
        check_lights(&lit([sphere])).unwrap();
    }

    #[test]
    fn check_lights_takes_at_most_1024_lights() {
        let lights = |count| lit(std::iter::repeat_n(light(RECT, TURNED), count));
        check_lights(&lights(1024)).unwrap();
        let error = check_lights(&lights(1025)).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::SceneTooLarge);
    }

    #[test]
    fn new_rejects_a_light_that_single_precision_cannot_hold() {
        let sphere = |radius| light(LightShape::Sphere { radius }, TURNED);
        let mut bright = light(RECT, TURNED);
        bright.emission.scale = f32::MAX;
        bright.emission.color.r = 2.0;
        for (light, problem) in [
            (sphere(1.0e30), "is too small or too large"),
            (sphere(1.0e-30), "is too small or too large"),
            (bright, "is too bright"),
        ] {
            let error = check_lights(&lit([light])).unwrap_err();
            assert_eq!(error.kind(), ErrorKind::InvalidValue);
            assert!(error.to_string().contains(problem), "{error}");
        }

        let far = lit([light(RECT, at([3.0e38, 0.0, 0.0]))]);
        check_lights(&far).unwrap();
        LightTable::new(&far, [3.0e38, 0.0, 0.0], ColorMode::Rgb).unwrap();
        let error = LightTable::new(&far, [-3.0e38, 0.0, 0.0], ColorMode::Rgb).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::InvalidValue);
        assert!(
            error.to_string().contains("too far from the camera"),
            "{error}"
        );
    }
}
