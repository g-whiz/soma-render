use super::blackbody::SECOND_RADIATION_CONSTANT;
use super::film::{
    DAYLIGHT_SAMPLES, DAYLIGHT_SPACING, Film, LONGEST_WAVELENGTH, Lobe, Node, SHORTEST_WAVELENGTH,
    X_LOBES, Y_LOBES, Z_LOBES, position,
};
use super::record::{DAYLIGHT_ILLUMINANT, NO_ILLUMINANT};
use crate::render::grid::{cell, round};

pub(crate) fn shader_constants() -> String {
    let film = Film::shared();
    let daylight: Vec<f64> = (0..DAYLIGHT_SAMPLES)
        .map(|sample| film.daylight(SHORTEST_WAVELENGTH + f64::from(sample) * DAYLIGHT_SPACING))
        .collect();
    let to_rgb = film.xyz_to_rgb();
    let rows = [0, 1, 2]
        .map(|row| list(&[to_rgb.x_axis, to_rgb.y_axis, to_rgb.z_axis].map(|column| column[row])));
    let numbers = [
        ("SHORTEST_WAVELENGTH", SHORTEST_WAVELENGTH),
        ("LONGEST_WAVELENGTH", LONGEST_WAVELENGTH),
        ("SECOND_RADIATION_CONSTANT", SECOND_RADIATION_CONSTANT),
        ("DAYLIGHT_SPACING", DAYLIGHT_SPACING),
        ("NO_ILLUMINANT", f64::from(NO_ILLUMINANT)),
        ("DAYLIGHT_ILLUMINANT", f64::from(DAYLIGHT_ILLUMINANT)),
    ]
    .map(|(name, value)| {
        let value = literal(value);
        format!("public static const float {name} = {value};\n")
    });
    let lobes = [
        lobes("X", &X_LOBES),
        lobes("Y", &Y_LOBES),
        lobes("Z", &Z_LOBES),
    ];
    format!(
        "import soma.color_matching;\n\n{}{}public static const float3x3 XYZ_TO_RGB = {{ {} }};\npublic static const int DAYLIGHT_SAMPLES = {DAYLIGHT_SAMPLES};\npublic static const float DAYLIGHT[DAYLIGHT_SAMPLES] = {};\n{}{}",
        numbers.concat(),
        lobes.concat(),
        rows.join(", "),
        list(&daylight),
        weights("REFLECTANCE", |node| node.daylight),
        weights("EMISSION", |_| 1.0)
    )
}

fn weights(name: &str, illuminant: impl Fn(&Node) -> f64) -> String {
    let mut sums = vec![[0.0; 3]; usize::from(DAYLIGHT_SAMPLES)];
    for node in Film::shared().nodes() {
        let (index, fraction) = cell(position(node.wavelength), DAYLIGHT_SAMPLES);
        for (index, part) in [(index, 1.0 - fraction), (index + 1, fraction)] {
            for (sum, weight) in sums[index].iter_mut().zip(node.rgb_weight) {
                *sum += weight * illuminant(node) * part;
            }
        }
    }
    let rows: Vec<String> = sums.iter().map(|sum| list(sum)).collect();
    let rows = rows.join(", ");
    format!("public static const float3 {name}_WEIGHTS[DAYLIGHT_SAMPLES] = {{ {rows} }};\n")
}

fn lobes(component: &str, lobes: &[Lobe]) -> String {
    let count = lobes.len();
    let lobes: Vec<String> = lobes
        .iter()
        .map(|lobe| {
            list(&[
                lobe.height,
                lobe.centre,
                lobe.inverse_width_below,
                lobe.inverse_width_above,
            ])
        })
        .collect();
    let lobes = lobes.join(", ");
    format!("public static const Lobe {component}_LOBES[{count}] = {{ {lobes} }};\n")
}

fn list(values: &[f64]) -> String {
    let values: Vec<String> = values.iter().copied().map(literal).collect();
    format!("{{ {} }}", values.join(", "))
}

fn literal(value: f64) -> String {
    format!("{:?}", round(value))
}
