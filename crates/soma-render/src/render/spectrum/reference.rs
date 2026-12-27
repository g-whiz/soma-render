use super::film::Film;
pub(in crate::render) use super::pbrt4::CIE_ILLUM_D6500 as DAYLIGHT;

fn lobe(offset: f64, inverse_width_below: f64, inverse_width_above: f64) -> f64 {
    let inverse_width = if offset < 0.0 {
        inverse_width_below
    } else {
        inverse_width_above
    };
    (-(offset * inverse_width).powi(2) / 2.0).exp()
}

pub(in crate::render) fn matching(nm: f64) -> [f64; 3] {
    [
        1.056 * lobe(nm - 599.8, 0.0264, 0.0323) + 0.362 * lobe(nm - 442.0, 0.0624, 0.0374)
            - 0.065 * lobe(nm - 501.1, 0.0490, 0.0382),
        0.286 * lobe(nm - 530.9, 0.0613, 0.0322) + 0.821 * lobe(nm - 568.8, 0.0213, 0.0247),
        0.681 * lobe(nm - 459.0, 0.0385, 0.0725) + 1.217 * lobe(nm - 437.0, 0.0845, 0.0278),
    ]
}

pub(in crate::render) fn xyz(spectrum: impl Fn(f64) -> f64, steps_per_nanometre: u32) -> [f64; 3] {
    let width = f64::from(steps_per_nanometre).recip();
    let mut sum = [0.0; 3];
    for step in 0..470 * steps_per_nanometre {
        let nm = 360.0 + (f64::from(step) + 0.5) * width;
        let power = spectrum(nm) * width;
        for (component, response) in sum.iter_mut().zip(matching(nm)) {
            *component += response * power;
        }
    }
    sum
}

pub(in crate::render) fn rgb(spectrum: impl Fn(f64) -> f64, steps_per_nanometre: u32) -> [f64; 3] {
    to_rgb(xyz(spectrum, steps_per_nanometre))
}

pub(in crate::render) fn to_rgb(xyz: [f64; 3]) -> [f64; 3] {
    Film::shared().xyz_to_rgb().apply_linear(xyz)
}

pub(in crate::render) fn rgb_under_daylight(
    spectrum: impl Fn(f64) -> f32,
    steps_per_nanometre: u32,
) -> [f64; 3] {
    let film = Film::shared();
    rgb(
        |nm| f64::from(spectrum(nm)) * film.daylight(nm),
        steps_per_nanometre,
    )
}
