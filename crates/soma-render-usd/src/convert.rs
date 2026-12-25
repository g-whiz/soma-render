use openusd::gf::{self, Mat4d};
use openusd::sdf::AssetPath;
use openusd::usd::{Attribute, TimeCode};
use openusd::vt::Value;
use soma_render::math::{Affine3, Rgb, Vec2, Vec3, Vec4};
use soma_render::scene::Transform;

use crate::problem::{Attempt, Failure};

const PROJECTIVE_TOLERANCE: f64 = 1.0e-9;

pub(crate) fn affine(matrix: &Mat4d) -> Attempt<Affine3> {
    let m = &matrix.0;
    let components = [m[0], m[1], m[2], m[4], m[5], m[6], m[8], m[9], m[10]]
        .into_iter()
        .chain([m[12], m[13], m[14]]);
    if components
        .into_iter()
        .any(|component| !component.is_finite() || component.abs() > f64::from(f32::MAX))
    {
        return Err(Failure::invalid(
            "the transform holds a number that is not finite in single precision",
        ));
    }
    let projective = [m[3], m[7], m[11], m[15] - 1.0];
    if projective
        .into_iter()
        .any(|component| !component.is_finite() || component.abs() > PROJECTIVE_TOLERANCE)
    {
        return Err(Failure::invalid("the transform has a projective part"));
    }
    Ok(Affine3 {
        x_axis: [m[0], m[1], m[2]],
        y_axis: [m[4], m[5], m[6]],
        z_axis: [m[8], m[9], m[10]],
        translation: [m[12], m[13], m[14]],
    })
}

pub(crate) fn placement(matrix: Affine3) -> Attempt<Transform> {
    let fits = [
        matrix.x_axis,
        matrix.y_axis,
        matrix.z_axis,
        matrix.translation,
    ]
    .into_iter()
    .flatten()
    .all(|component| component.is_finite() && component.abs() <= f64::from(f32::MAX));
    if !fits {
        return Err(Failure::invalid(
            "the transform to world space holds a number that is not finite in single precision",
        ));
    }
    Transform::new(matrix)
        .map_err(|_error| Failure::unsupported("the transform to world space has no inverse"))
}

pub(crate) fn value(attribute: &Attribute, time: Option<TimeCode>) -> Attempt<Option<Value>> {
    Ok(attribute
        .get_at::<Value>(time)?
        .filter(|value| !matches!(value, Value::None)))
}

pub(crate) fn differs_from_default(attribute: &Attribute, time: Option<TimeCode>) -> Attempt<bool> {
    let Some(default) = attribute.fallback_value()? else {
        return Ok(false);
    };
    Ok(value(attribute, time)?.is_some_and(|value| value != default))
}

fn required<T>(
    attribute: &Attribute,
    time: Option<TimeCode>,
    convert: impl FnOnce(Value) -> Option<T>,
) -> Attempt<T> {
    optional(attribute, time, convert)?
        .ok_or_else(|| Failure::invalid(format!("{} has no value", attribute.name())))
}

fn optional<T>(
    attribute: &Attribute,
    time: Option<TimeCode>,
    convert: impl FnOnce(Value) -> Option<T>,
) -> Attempt<Option<T>> {
    let Some(value) = value(attribute, time)? else {
        return Ok(None);
    };
    convert(value).map(Some).ok_or_else(|| {
        Failure::invalid(format!(
            "{} holds a value of the wrong type",
            attribute.name()
        ))
    })
}

pub(crate) fn number(attribute: &Attribute, time: Option<TimeCode>) -> Attempt<f32> {
    required(attribute, time, |value| match value {
        Value::Float(number) => Some(number),
        Value::Double(number) => Some(narrow(number)),
        Value::Half(number) => Some(number.to_f32()),
        _ => None,
    })
}

pub(crate) fn flag(attribute: &Attribute, time: Option<TimeCode>) -> Attempt<bool> {
    required(attribute, time, |value| match value {
        Value::Bool(flag) => Some(flag),
        _ => None,
    })
}

pub(crate) fn token(attribute: &Attribute, time: Option<TimeCode>) -> Attempt<String> {
    required(attribute, time, |value| match value {
        Value::Token(token) => Some(token.to_string()),
        _ => None,
    })
}

pub(crate) fn asset(attribute: &Attribute, time: Option<TimeCode>) -> Attempt<Option<AssetPath>> {
    optional(attribute, time, |value| match value {
        Value::AssetPath(asset) => Some(asset),
        _ => None,
    })
}

pub(crate) fn pair(attribute: &Attribute, time: Option<TimeCode>) -> Attempt<[f32; 2]> {
    required(attribute, time, |value| match value {
        Value::Vec2f(pair) => Some([pair.x, pair.y]),
        _ => None,
    })
}

pub(crate) fn color(attribute: &Attribute, time: Option<TimeCode>) -> Attempt<Rgb> {
    required(attribute, time, |value| {
        vec3(&value).map(|Vec3 { x: r, y: g, z: b }| Rgb { r, g, b })
    })
}

pub(crate) fn integers(attribute: &Attribute, time: Option<TimeCode>) -> Attempt<Option<Vec<i32>>> {
    optional(attribute, time, |value| match value {
        Value::IntVec(values) => Some(values),
        _ => None,
    })
}

pub(crate) fn vec3_array(
    attribute: &Attribute,
    time: Option<TimeCode>,
) -> Attempt<Option<Vec<Vec3>>> {
    optional(attribute, time, |value| match value {
        Value::Vec3fVec(values) => Some(values.into_iter().map(from_vec3f).collect()),
        Value::Vec3dVec(values) => Some(values.into_iter().map(from_vec3d).collect()),
        Value::Vec3hVec(values) => Some(values.into_iter().map(from_vec3h).collect()),
        single => vec3(&single).map(|single| vec![single]),
    })
}

pub(crate) fn vec2_array(value: Value) -> Option<Vec<Vec2>> {
    match value {
        Value::Vec2fVec(values) => Some(values.into_iter().map(from_vec2f).collect()),
        Value::Vec2dVec(values) => Some(values.into_iter().map(from_vec2d).collect()),
        Value::Vec2hVec(values) => Some(values.into_iter().map(from_vec2h).collect()),
        single => vec2(&single).map(|single| vec![single]),
    }
}

pub(crate) fn vec2(value: &Value) -> Option<Vec2> {
    match value {
        Value::Vec2f(vector) => Some(from_vec2f(*vector)),
        Value::Vec2d(vector) => Some(from_vec2d(*vector)),
        Value::Vec2h(vector) => Some(from_vec2h(*vector)),
        _ => None,
    }
}

pub(crate) fn vec3(value: &Value) -> Option<Vec3> {
    match value {
        Value::Vec3f(vector) => Some(from_vec3f(*vector)),
        Value::Vec3d(vector) => Some(from_vec3d(*vector)),
        Value::Vec3h(vector) => Some(from_vec3h(*vector)),
        _ => None,
    }
}

pub(crate) fn vec4(value: &Value) -> Option<Vec4> {
    let [x, y, z, w] = match value {
        Value::Vec4f(vector) => [vector.x, vector.y, vector.z, vector.w],
        Value::Vec4d(vector) => [vector.x, vector.y, vector.z, vector.w].map(narrow),
        Value::Vec4h(vector) => [vector.x, vector.y, vector.z, vector.w].map(gf::f16::to_f32),
        _ => return None,
    };
    Some(Vec4 { x, y, z, w })
}

fn from_vec2f(vector: gf::Vec2f) -> Vec2 {
    Vec2 {
        x: vector.x,
        y: vector.y,
    }
}

fn from_vec2d(vector: gf::Vec2d) -> Vec2 {
    Vec2 {
        x: narrow(vector.x),
        y: narrow(vector.y),
    }
}

fn from_vec2h(vector: gf::Vec2h) -> Vec2 {
    Vec2 {
        x: vector.x.to_f32(),
        y: vector.y.to_f32(),
    }
}

fn from_vec3f(vector: gf::Vec3f) -> Vec3 {
    Vec3 {
        x: vector.x,
        y: vector.y,
        z: vector.z,
    }
}

fn from_vec3d(vector: gf::Vec3d) -> Vec3 {
    Vec3 {
        x: narrow(vector.x),
        y: narrow(vector.y),
        z: narrow(vector.z),
    }
}

fn from_vec3h(vector: gf::Vec3h) -> Vec3 {
    Vec3 {
        x: vector.x.to_f32(),
        y: vector.y.to_f32(),
        z: vector.z.to_f32(),
    }
}

#[expect(
    clippy::cast_possible_truncation,
    reason = "the nearest single precision number is wanted, and an overflow gives an infinity that the scene rejects"
)]
pub(crate) fn narrow(number: f64) -> f32 {
    number as f32
}

#[cfg(test)]
mod tests {
    use super::{affine, placement};
    use crate::diagnostic::DiagnosticKind;
    use crate::problem::Failure;
    use openusd::gf::Mat4d;
    use soma_render::math::Affine3;

    fn kind<T>(result: Result<T, Failure>) -> Option<DiagnosticKind> {
        match result {
            Err(Failure::Problem(problem)) => Some(problem.kind),
            _ => None,
        }
    }

    #[test]
    fn affine_rejects_each_projective_and_non_finite_component() {
        assert!(affine(&Mat4d::IDENTITY).is_ok());
        for index in [3, 7, 11, 15] {
            let mut matrix = Mat4d::IDENTITY;
            matrix.0[index] = 0.5;
            assert_eq!(kind(affine(&matrix)), Some(DiagnosticKind::InvalidData));
        }
        for index in 0..16 {
            let mut matrix = Mat4d::IDENTITY;
            matrix.0[index] = f64::NAN;
            assert_eq!(kind(affine(&matrix)), Some(DiagnosticKind::InvalidData));
        }
    }

    #[test]
    fn placement_tells_a_singular_matrix_from_a_non_finite_one() {
        let flat = Affine3 {
            z_axis: [0.0; 3],
            ..Affine3::IDENTITY
        };
        assert_eq!(kind(placement(flat)), Some(DiagnosticKind::Unsupported));
        let far = Affine3 {
            translation: [1.0e39, 0.0, 0.0],
            ..Affine3::IDENTITY
        };
        assert_eq!(kind(placement(far)), Some(DiagnosticKind::InvalidData));
    }
}
