use crate::math::{Affine3, cross, dot};
use crate::scene::{Camera, Mesh};

pub(super) const WIDTH: u32 = 96;
pub(super) const HEIGHT: u32 = 64;

const EDGE_MARGIN: f64 = 1.0e-3;

#[derive(Default)]
pub(super) struct Surface {
    pub(super) depth: f64,
    pub(super) normal: [f64; 3],
    pub(super) position: [f64; 3],
    pub(super) barycentrics: [f64; 2],
    pub(super) instance: usize,
    pub(super) triangle: usize,
}

pub(super) enum Expected {
    Surface(Surface),
    Nothing,
    Uncertain,
}

pub(super) fn length(vector: [f64; 3]) -> f64 {
    dot(vector, vector).sqrt()
}

pub(super) fn minus(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

pub(super) fn pixel_centre(column: u32, row: u32) -> [f64; 2] {
    [column, row].map(|index| f64::from(index) + 0.5)
}

pub(super) fn film_ray(camera: &Camera, column: u32, row: u32) -> [f64; 3] {
    film_ray_through(camera, pixel_centre(column, row))
}

fn film_ray_through(camera: &Camera, [column, row]: [f64; 2]) -> [f64; 3] {
    let [width, height] = [WIDTH, HEIGHT].map(f64::from);
    let film_width = f64::from(camera.aperture[0]);
    let film_height = film_width * height / width;
    let [shift_x, shift_y] = camera.aperture_offset.map(f64::from);
    [
        film_width * (column / width - 0.5) + shift_x,
        film_height * (0.5 - row / height) + shift_y,
        -f64::from(camera.focal_length),
    ]
}

pub(super) fn cast(placed: &[(Mesh, Affine3)], camera: &Camera, column: u32, row: u32) -> Expected {
    cast_through(placed, camera, pixel_centre(column, row))
}

pub(super) fn cast_through(
    placed: &[(Mesh, Affine3)],
    camera: &Camera,
    film_position: [f64; 2],
) -> Expected {
    let view = camera.transform.matrix();
    let local = film_ray_through(camera, film_position);
    let direction = view.apply_linear(local);
    let axis_length = length(view.z_axis);
    let [near, far] = camera.clipping_range.map(f64::from);

    let mut nearest: Option<Surface> = None;
    for (instance, (mesh, matrix)) in placed.iter().enumerate() {
        let facing = dot(matrix.x_axis, cross(matrix.y_axis, matrix.z_axis)).signum();
        let to_camera = minus(matrix.translation, view.translation);
        for (triangle, corners) in mesh.triangles().iter().enumerate() {
            let [a, b, c] = corners.map(|index| {
                let point = mesh.points()[usize::try_from(index).unwrap()];
                let turned = matrix.apply_linear([point.x, point.y, point.z].map(f64::from));
                [0, 1, 2].map(|axis| turned[axis] + to_camera[axis])
            });
            let normal = cross(minus(b, a), minus(c, a));
            let size = dot(normal, normal);
            let steepness = dot(normal, direction);
            if steepness == 0.0 {
                continue;
            }
            let distance = dot(normal, a) / steepness;
            let point = direction.map(|component| component * distance);
            let [third, first, second] = [(a, b), (b, c), (c, a)]
                .map(|(from, to)| dot(cross(minus(to, from), minus(point, from)), normal) / size);
            let margin = first.min(second).min(third);
            let along_axis = distance * -local[2] * axis_length;
            if margin < -EDGE_MARGIN || !(near..=far).contains(&along_axis) {
                continue;
            }
            if margin < EDGE_MARGIN {
                return Expected::Uncertain;
            }
            let depth = distance * length(direction);
            if nearest.as_ref().is_none_or(|found| depth < found.depth) {
                let scale = facing / size.sqrt();
                nearest = Some(Surface {
                    depth,
                    normal: normal.map(|component| component * scale),
                    position: point,
                    barycentrics: [second, third],
                    instance,
                    triangle,
                });
            }
        }
    }
    nearest.map_or(Expected::Nothing, Expected::Surface)
}
