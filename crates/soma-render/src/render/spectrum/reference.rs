use super::film::Film;

fn bell(offset: f64, below: f64, above: f64) -> f64 {
    let inverse_sigma = if offset < 0.0 { below } else { above };
    (-(offset * inverse_sigma).powi(2) / 2.0).exp()
}

fn matching(nm: f64) -> [f64; 3] {
    [
        1.056 * bell(nm - 599.8, 0.0264, 0.0323) + 0.362 * bell(nm - 442.0, 0.0624, 0.0374)
            - 0.065 * bell(nm - 501.1, 0.0490, 0.0382),
        0.286 * bell(nm - 530.9, 0.0613, 0.0322) + 0.821 * bell(nm - 568.8, 0.0213, 0.0247),
        0.681 * bell(nm - 459.0, 0.0385, 0.0725) + 1.217 * bell(nm - 437.0, 0.0845, 0.0278),
    ]
}

pub(super) fn xyz(spectrum: impl Fn(f64) -> f64, steps_per_nanometre: u32) -> [f64; 3] {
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

pub(super) fn rgb(spectrum: impl Fn(f64) -> f64, steps_per_nanometre: u32) -> [f64; 3] {
    Film::shared()
        .xyz_to_rgb()
        .apply_linear(xyz(spectrum, steps_per_nanometre))
}

pub(super) fn rgb_under_daylight(
    spectrum: impl Fn(f64) -> f32,
    steps_per_nanometre: u32,
) -> [f64; 3] {
    let film = Film::shared();
    rgb(
        |nm| f64::from(spectrum(nm)) * film.daylight(nm),
        steps_per_nanometre,
    )
}
