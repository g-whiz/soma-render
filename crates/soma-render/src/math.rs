//! Vectors, colours, and transforms.
//!
//! These are plain records of numbers, which the types of
//! [`scene`](crate::scene) hold. Coordinates are right-handed. Vertex data uses
//! [`Vec2`], [`Vec3`], and [`Vec4`] in single precision, and transforms use
//! [`Affine3`] in double precision, so that an object far from the origin keeps
//! its precision.

use std::ops::Mul;

/// A vector with two components, such as a pair of texture coordinates.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
#[expect(
    clippy::exhaustive_structs,
    reason = "callers write literals of this type, and a vector has a fixed set of components"
)]
pub struct Vec2 {
    /// The first component.
    pub x: f32,
    /// The second component.
    pub y: f32,
}

impl Vec2 {
    pub(crate) fn is_finite(self) -> bool {
        self.x.is_finite() && self.y.is_finite()
    }
}

/// A vector with three components, such as a point or a direction.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
#[expect(
    clippy::exhaustive_structs,
    reason = "callers write literals of this type, and a vector has a fixed set of components"
)]
pub struct Vec3 {
    /// The first component.
    pub x: f32,
    /// The second component.
    pub y: f32,
    /// The third component.
    pub z: f32,
}

impl Vec3 {
    pub(crate) fn is_finite(self) -> bool {
        self.x.is_finite() && self.y.is_finite() && self.z.is_finite()
    }

    pub(crate) fn to_f64(self) -> [f64; 3] {
        [self.x.into(), self.y.into(), self.z.into()]
    }
}

/// A vector with four components, such as a parameter of a material.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
#[expect(
    clippy::exhaustive_structs,
    reason = "callers write literals of this type, and a vector has a fixed set of components"
)]
pub struct Vec4 {
    /// The first component.
    pub x: f32,
    /// The second component.
    pub y: f32,
    /// The third component.
    pub z: f32,
    /// The fourth component.
    pub w: f32,
}

impl Vec4 {
    pub(crate) fn is_finite(self) -> bool {
        self.x.is_finite() && self.y.is_finite() && self.z.is_finite() && self.w.is_finite()
    }
}

/// A linear colour with the red, green, and blue primaries of Rec. 709.
///
/// Linear means that the numbers are proportional to light, without the curve
/// that image files for screens apply. Rec. 709 is the standard that defines
/// the primaries of high-definition television and of sRGB.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
#[expect(
    clippy::exhaustive_structs,
    reason = "callers write literals of this type, and a colour has a fixed set of components"
)]
pub struct Rgb {
    /// The amount of red.
    pub r: f32,
    /// The amount of green.
    pub g: f32,
    /// The amount of blue.
    pub b: f32,
}

impl Rgb {
    pub(crate) fn is_finite(self) -> bool {
        self.r.is_finite() && self.g.is_finite() && self.b.is_finite()
    }
}

/// A transform that scales, rotates, shears, and moves points.
///
/// The point `p` becomes `x_axis * p.x + y_axis * p.y + z_axis * p.z +
/// translation`, so the three axes are the columns of a matrix that acts on
/// column vectors. The product `a * b` applies `b` first and then `a`.
///
/// This type accepts any numbers. A [`Transform`](crate::scene::Transform)
/// holds one that is finite and can be inverted.
///
/// # Examples
///
/// ```
/// use soma_render::math::Affine3;
///
/// let double = Affine3 {
///     x_axis: [2.0, 0.0, 0.0],
///     y_axis: [0.0, 2.0, 0.0],
///     z_axis: [0.0, 0.0, 2.0],
///     translation: [0.0, 0.0, 0.0],
/// };
/// let shift = Affine3 { translation: [1.0, 0.0, 0.0], ..Affine3::IDENTITY };
///
/// assert_eq!((double * shift).translation, [2.0, 0.0, 0.0]);
/// assert_eq!((shift * double).translation, [1.0, 0.0, 0.0]);
/// ```
#[derive(Clone, Copy, Debug, PartialEq)]
#[expect(
    clippy::exhaustive_structs,
    reason = "callers write literals of this type, and an affine transform has a fixed set of columns"
)]
pub struct Affine3 {
    /// The image of the X axis, which is the first column of the matrix.
    pub x_axis: [f64; 3],
    /// The image of the Y axis, which is the second column of the matrix.
    pub y_axis: [f64; 3],
    /// The image of the Z axis, which is the third column of the matrix.
    pub z_axis: [f64; 3],
    /// The image of the origin.
    pub translation: [f64; 3],
}

const SINGULAR_TOLERANCE: f64 = 4.0 * f64::EPSILON;

impl Affine3 {
    /// The transform that leaves every point where it is.
    pub const IDENTITY: Self = Self {
        x_axis: [1.0, 0.0, 0.0],
        y_axis: [0.0, 1.0, 0.0],
        z_axis: [0.0, 0.0, 1.0],
        translation: [0.0, 0.0, 0.0],
    };

    /// Returns whether every component is finite and within the range of
    /// [`f32`].
    ///
    /// A [`Transform`](crate::scene::Transform) accepts no other matrix. Call
    /// this before [`Transform::new`](crate::scene::Transform::new) to tell a
    /// matrix with a number out of range from a matrix without an inverse.
    #[must_use]
    pub fn fits_f32(&self) -> bool {
        [self.x_axis, self.y_axis, self.z_axis, self.translation]
            .as_flattened()
            .iter()
            .all(|component| component.abs() <= f64::from(f32::MAX))
    }

    pub(crate) fn has_inverse(&self) -> bool {
        let (_, determinant) = self.cofactors();
        let Self {
            x_axis: x,
            y_axis: y,
            z_axis: z,
            translation: _,
        } = *self;
        let magnitude = x[0].abs() * ((y[1] * z[2]).abs() + (y[2] * z[1]).abs())
            + x[1].abs() * ((y[2] * z[0]).abs() + (y[0] * z[2]).abs())
            + x[2].abs() * ((y[0] * z[1]).abs() + (y[1] * z[0]).abs());
        determinant.is_normal() && determinant.abs() > SINGULAR_TOLERANCE * magnitude
    }

    pub(crate) fn inverse(&self) -> Self {
        let (cofactors, determinant) = self.cofactors();
        let rows = cofactors.map(|row| row.map(|component| component / determinant));
        let column = |index: usize| rows.map(|row| row[index]);
        Self {
            x_axis: column(0),
            y_axis: column(1),
            z_axis: column(2),
            translation: rows.map(|row| -dot(row, self.translation)),
        }
    }

    fn cofactors(&self) -> ([[f64; 3]; 3], f64) {
        let Self {
            x_axis: x,
            y_axis: y,
            z_axis: z,
            translation: _,
        } = *self;
        let rows = [cross(y, z), cross(z, x), cross(x, y)];
        (rows, dot(x, rows[0]))
    }

    pub(crate) fn apply_linear(&self, vector: [f64; 3]) -> [f64; 3] {
        let [x, y, z] = vector;
        [0, 1, 2].map(|row| self.x_axis[row] * x + self.y_axis[row] * y + self.z_axis[row] * z)
    }
}

impl Mul for Affine3 {
    type Output = Self;

    fn mul(self, right: Self) -> Self {
        let moved = self.apply_linear(right.translation);
        Self {
            x_axis: self.apply_linear(right.x_axis),
            y_axis: self.apply_linear(right.y_axis),
            z_axis: self.apply_linear(right.z_axis),
            translation: [0, 1, 2].map(|row| moved[row] + self.translation[row]),
        }
    }
}

pub(crate) fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

pub(crate) fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

pub(crate) fn scaled(vector: [f64; 3], factor: f64) -> [f64; 3] {
    vector.map(|component| component * factor)
}

pub(crate) fn unit(vector: [f64; 3]) -> [f64; 3] {
    let length = dot(vector, vector).sqrt();
    vector.map(|component| component / length)
}

#[cfg(test)]
mod tests {
    use super::{Affine3, Rgb, Vec2, Vec3, Vec4};

    fn sample_columns(count: usize) -> Vec<[[i32; 3]; 4]> {
        let mut state = 0x2545_f491_4f6c_dd1d_u64;
        let mut next = move || {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            i32::try_from(state % 8192).unwrap() - 4096
        };
        (0..count)
            .map(|_| {
                let mut columns = [[0; 3]; 4].map(|column| column.map(|_: i32| next()));
                for (axis, column) in columns.iter_mut().take(3).enumerate() {
                    column[axis] += 16384;
                }
                columns
            })
            .collect()
    }

    fn from_columns(columns: [[i32; 3]; 4]) -> Affine3 {
        let [x_axis, y_axis, z_axis, translation] =
            columns.map(|column| column.map(|value| f64::from(value) / 1024.0));
        Affine3 {
            x_axis,
            y_axis,
            z_axis,
            translation,
        }
    }

    #[expect(
        clippy::cast_precision_loss,
        reason = "the quotient has 60 fractional bits, so rounding it changes the result far less than the tolerance of the test"
    )]
    fn ratio(numerator: i128, denominator: i128) -> f64 {
        let scaled = numerator * (1 << 60) / denominator;
        scaled as f64 / (1_u64 << 60) as f64
    }

    fn exact_inverse(columns: [[i32; 3]; 4]) -> [[f64; 3]; 4] {
        let [x, y, z, t] = columns.map(|column| column.map(i128::from));
        let minor = |a: [i128; 3], b: [i128; 3], i: usize, j: usize| a[i] * b[j] - a[j] * b[i];
        let adjugate = [(y, z), (z, x), (x, y)]
            .map(|(a, b)| [minor(a, b, 1, 2), minor(a, b, 2, 0), minor(a, b, 0, 1)]);
        let sum =
            |row: usize, v: [i128; 3]| -> i128 { (0..3).map(|i| adjugate[row][i] * v[i]).sum() };
        let determinant = sum(0, x);
        let linear = [0, 1, 2]
            .map(|column| [0, 1, 2].map(|row| ratio(adjugate[row][column] * 1024, determinant)));
        let moved = [0, 1, 2].map(|row| ratio(-sum(row, t), determinant));
        [linear[0], linear[1], linear[2], moved]
    }

    #[test]
    fn inverse_matches_exact_integer_arithmetic() {
        const TOLERANCE: f64 = 1.0e-14;
        let mut largest = (0.0, None);
        for columns in sample_columns(10_000) {
            assert!(from_columns(columns).has_inverse());
            let inverse = from_columns(columns).inverse();
            let actual = [
                inverse.x_axis,
                inverse.y_axis,
                inverse.z_axis,
                inverse.translation,
            ];
            let expected = exact_inverse(columns);
            for (a, e) in actual.as_flattened().iter().zip(expected.as_flattened()) {
                let error = (a - e).abs();
                if error > largest.0 {
                    largest = (error, Some(columns));
                }
            }
        }
        println!(
            "largest error {:e} for {:?}, margin {}",
            largest.0,
            largest.1,
            TOLERANCE / largest.0
        );
        assert!(largest.0 * 8.0 <= TOLERANCE, "{largest:?}");
    }

    #[test]
    fn product_applies_the_right_transform_first() {
        let turn = Affine3 {
            x_axis: [0.0, 1.0, 0.0],
            y_axis: [-1.0, 0.0, 0.0],
            z_axis: [0.0, 0.0, 1.0],
            translation: [10.0, 20.0, 30.0],
        };
        let stretch = Affine3 {
            x_axis: [2.0, 0.0, 0.0],
            y_axis: [0.0, 3.0, 0.0],
            z_axis: [0.0, 0.0, 4.0],
            translation: [1.0, 2.0, 3.0],
        };

        let expected = Affine3 {
            x_axis: [0.0, 2.0, 0.0],
            y_axis: [-3.0, 0.0, 0.0],
            z_axis: [0.0, 0.0, 4.0],
            translation: [8.0, 21.0, 33.0],
        };
        assert_eq!(turn * stretch, expected);
        assert_eq!(turn * Affine3::IDENTITY, turn);
        assert_eq!(Affine3::IDENTITY * turn, turn);
    }

    #[test]
    fn has_inverse_rejects_singular_matrices() {
        let flat = Affine3 {
            z_axis: [0.0; 3],
            ..Affine3::IDENTITY
        };
        let rounded = Affine3 {
            x_axis: [0.1, 0.2, 0.3],
            y_axis: [0.4, 0.5, 0.6],
            z_axis: [0.7, 0.8, 0.9],
            translation: [0.0; 3],
        };

        assert!(!flat.has_inverse());
        assert!(!rounded.has_inverse());
    }

    #[test]
    fn has_inverse_accepts_small_and_uneven_scales() {
        let scale = |x, y, z| Affine3 {
            x_axis: [x, 0.0, 0.0],
            y_axis: [0.0, y, 0.0],
            z_axis: [0.0, 0.0, z],
            translation: [0.0; 3],
        };

        assert!(scale(1.0e-30, 1.0e-30, 1.0e-30).has_inverse());
        assert!(scale(1.0e-20, 1.0, 1.0e20).has_inverse());
        assert!(scale(-1.0, 1.0, 1.0).has_inverse());
    }

    #[test]
    fn has_inverse_rejects_non_finite_matrices() {
        for value in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            let matrix = Affine3 {
                x_axis: [value, 0.0, 0.0],
                ..Affine3::IDENTITY
            };
            assert!(!matrix.has_inverse(), "{value}");
        }
    }

    #[test]
    fn fits_f32_rejects_each_component_that_overflows() {
        assert!(Affine3::IDENTITY.fits_f32());
        for value in [f64::NAN, f64::INFINITY, -1.0e39] {
            for index in 0..12 {
                let mut columns = [[0.0; 3]; 4];
                columns.as_flattened_mut()[index] = value;
                let [x_axis, y_axis, z_axis, translation] = columns;
                let matrix = Affine3 {
                    x_axis,
                    y_axis,
                    z_axis,
                    translation,
                };
                assert!(!matrix.fits_f32(), "{value} at {index}");
            }
        }
    }

    #[test]
    fn is_finite_checks_every_component() {
        for index in 0..4 {
            let [x, y, z, w] = [0, 1, 2, 3].map(|slot| if slot == index { f32::NAN } else { 0.0 });
            assert!(!Vec4 { x, y, z, w }.is_finite());
            assert_eq!(Vec3 { x, y, z }.is_finite(), index == 3);
            assert_eq!(Rgb { r: x, g: y, b: z }.is_finite(), index == 3);
            assert_eq!(Vec2 { x, y }.is_finite(), index >= 2);
        }
    }
}
