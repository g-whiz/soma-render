use super::check::require;
use crate::Result;
use crate::math::Affine3;

/// A transform from the space of an item to the space of the world.
///
/// The matrix has an inverse, and every number of the two is finite in single
/// precision, which the renderer needs. The determinant of a matrix is the
/// factor by which it scales volumes, and it is negative when the matrix mirrors
/// the item. The front of a triangle then stays the side that is the front in
/// the space of the object.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Transform {
    matrix: Affine3,
}

impl Transform {
    /// Creates a transform from a matrix.
    ///
    /// Use this for the placement of an instance, a light, or a camera.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_render::math::Affine3;
    /// use soma_render::scene::Transform;
    ///
    /// let matrix = Affine3 { translation: [0.0, 2.0, 0.0], ..Affine3::IDENTITY };
    /// let transform = Transform::new(matrix)?;
    /// assert_eq!(transform.matrix(), &matrix);
    ///
    /// let flat = Affine3 { z_axis: [0.0; 3], ..Affine3::IDENTITY };
    /// assert!(Transform::new(flat).is_err());
    /// # Ok::<(), soma_render::Error>(())
    /// ```
    ///
    /// # Errors
    ///
    /// Returns [`ErrorKind::InvalidValue`](crate::ErrorKind::InvalidValue) in
    /// these cases:
    ///
    /// - A number of the matrix or of its inverse is not finite, or is too
    ///   large for an [`f32`].
    /// - The matrix has no inverse. This includes a matrix whose determinant,
    ///   the factor by which it scales volumes, is so close to zero that
    ///   rounding hides its sign.
    pub fn new(matrix: Affine3) -> Result<Self> {
        const OPERATION: &str = "create transform";
        require(
            matrix.fits_f32(),
            OPERATION,
            "a component of the matrix is not finite in single precision",
        )?;
        require(
            matrix.has_inverse() && matrix.inverse().fits_f32(),
            OPERATION,
            "the matrix has no inverse that is finite in single precision",
        )?;
        Ok(Self { matrix })
    }

    /// Returns the matrix of this transform.
    #[must_use]
    pub fn matrix(&self) -> &Affine3 {
        &self.matrix
    }

    /// Returns the matrix that undoes this transform.
    ///
    /// Use this to bring a point or a ray from the space of the world into the
    /// space of the item. It cannot fail, because every transform has an
    /// inverse. Each call computes the matrix again.
    ///
    /// # Examples
    ///
    /// ```
    /// use soma_render::math::Affine3;
    /// use soma_render::scene::Transform;
    ///
    /// let matrix = Affine3 { translation: [0.0, 2.0, 0.0], ..Affine3::IDENTITY };
    /// let transform = Transform::new(matrix)?;
    /// assert_eq!(transform.inverse().translation, [0.0, -2.0, 0.0]);
    /// # Ok::<(), soma_render::Error>(())
    /// ```
    #[must_use]
    pub fn inverse(&self) -> Affine3 {
        self.matrix.inverse()
    }
}

#[cfg(test)]
mod tests {
    use super::Transform;
    use crate::ErrorKind;
    use crate::math::Affine3;

    fn kind(matrix: Affine3) -> Option<ErrorKind> {
        Transform::new(matrix).err().map(|error| error.kind())
    }

    fn with_x_scale(scale: f64) -> Affine3 {
        Affine3 {
            x_axis: [scale, 0.0, 0.0],
            ..Affine3::IDENTITY
        }
    }

    #[test]
    fn new_rejects_a_matrix_that_overflows_single_precision() {
        let matrix = with_x_scale(1.0e39);
        assert!(matrix.has_inverse());
        assert_eq!(kind(matrix), Some(ErrorKind::InvalidValue));
    }

    #[test]
    fn new_rejects_an_inverse_that_overflows_single_precision() {
        let matrix = with_x_scale(1.0e-39);
        assert!(matrix.has_inverse());
        assert_eq!(kind(matrix), Some(ErrorKind::InvalidValue));
    }

    #[test]
    fn new_rejects_a_singular_matrix() {
        assert_eq!(kind(with_x_scale(0.0)), Some(ErrorKind::InvalidValue));
    }

    #[test]
    fn inverse_undoes_the_transform() {
        let matrix = Affine3 {
            x_axis: [0.0, 2.0, 0.0],
            y_axis: [-4.0, 0.0, 0.0],
            z_axis: [0.0, 1.0, 0.5],
            translation: [3.0, 5.0, 7.0],
        };
        let inverse = Transform::new(matrix).unwrap().inverse();
        assert_eq!(matrix * inverse, Affine3::IDENTITY);
        assert_eq!(inverse * matrix, Affine3::IDENTITY);
    }

    #[test]
    fn new_accepts_a_mirror() {
        assert_eq!(kind(with_x_scale(-1.0)), None);
    }
}
