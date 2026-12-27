mod gpu {
    use slango::{Buffer, Module};

    use crate::gpu::GpuContext;
    use crate::gpu::kernel::KernelSource;
    use crate::math::Rgb;
    use crate::render::grid::round;
    use crate::render::spectrum::{SpectrumRecord, reference};
    use crate::render::testing::context;
    use crate::render::{ColorMode, WavelengthCount};

    const TABLE_SAMPLES: usize = 95;
    const EVEN_SAMPLES: u16 = 16_384;
    const LARGEST_COUNT: u32 = 8;
    const WIDTH: f64 = 470.0;

    const PROBE: KernelSource = KernelSource {
        file: "color.slang",
        body: r#"
import soma.spectrum;

static const int TABLE_SAMPLES = 95;

struct ProbeInputs
{
    SpectrumRecord first;
    SpectrumRecord second;
    StructuredBuffer<float> numbers;
    StructuredBuffer<float> table;
}

struct ProbeOutputs
{
    RWStructuredBuffer<float4> results;
    RWStructuredBuffer<float4> stored;
}

ParameterBlock<ProbeInputs> inputs;
ParameterBlock<ProbeOutputs> outputs;

void write(uint index, SceneColor color, SceneColor.Domain domain)
{
    outputs.results[index] = float4(SceneColor.toWorkingRgb(color, domain), 0.0);
}

[shader("compute")]
[numthreads(64, 1, 1)]
void reflect(uint3 thread : SV_DispatchThreadID)
{
    SceneColor.Domain domain = SceneColor.sampleDomain(inputs.numbers[thread.x]);
    SceneColor reflectance = SceneColor.evaluate(inputs.first, domain);
    write(thread.x, reflectance.times(SceneColor.evaluate(inputs.second, domain)), domain);
}

[shader("compute")]
[numthreads(64, 1, 1)]
void reflectAfterDispersion(uint3 thread : SV_DispatchThreadID)
{
    SceneColor.Domain domain = SceneColor.sampleDomain(inputs.numbers[thread.x]);
    SceneColor throughput = SceneColor.evaluate(inputs.first, domain).keepHero();
    SceneColor ratio = SceneColor.constant(1.0).keepHero();
    SceneColor light = throughput.times(SceneColor.evaluate(inputs.second, domain));
    write(thread.x, light.scaled(1.0 / ratio.mean()), domain);
}

[shader("compute")]
[numthreads(64, 1, 1)]
void combine(uint3 thread : SV_DispatchThreadID)
{
    SceneColor.Domain domain = SceneColor.sampleDomain(inputs.numbers[thread.x]);
    SceneColor first = SceneColor.evaluate(inputs.first, domain);
    SceneColor second = SceneColor.evaluate(inputs.second, domain);
    uint start = 8 * thread.x;
    write(start, first.plus(second), domain);
    write(start + 1, first.times(second), domain);
    write(start + 2, first.dividedBy(second), domain);
    write(start + 3, first.scaled(3.0), domain);
    write(start + 4, SceneColor.constant(0.75), domain);
    write(start + 5, first.keepHero(), domain);
    write(start + 6, first.scaled(2.0).plus(SceneColor.constant(-0.5)).saturated(), domain);
    outputs.results[start + 7] = float4(first.hero(), first.mean(), first.keepHero().mean(), 0.0);
}

[shader("compute")]
[numthreads(64, 1, 1)]
void store(uint3 thread : SV_DispatchThreadID)
{
    SceneColor.Domain domain = SceneColor.sampleDomain(inputs.numbers[thread.x]);
    SceneColor.evaluate(inputs.first, domain).store(outputs.stored, thread.x);
}

[shader("compute")]
[numthreads(64, 1, 1)]
void load(uint3 thread : SV_DispatchThreadID)
{
    SceneColor.Domain domain = SceneColor.sampleDomain(inputs.numbers[thread.x]);
    SceneColor original = SceneColor.evaluate(inputs.first, domain);
    SceneColor loaded = SceneColor.load(outputs.stored, thread.x);
    outputs.results[2 * thread.x] = float4(SceneColor.toWorkingRgb(original, domain), original.largest());
    outputs.results[2 * thread.x + 1] = float4(SceneColor.toWorkingRgb(loaded, domain), loaded.largest());
}

[shader("compute")]
[numthreads(64, 1, 1)]
void evaluateSpectra(uint3 thread : SV_DispatchThreadID)
{
    float wavelength = inputs.numbers[thread.x];
    SigmoidSpectrum sigmoid = {inputs.first.coefficients.xyz};
    BlackbodySpectrum body = {inputs.second.rgb.w};
    DaylightSpectrum daylight = {};
    TabulatedSpectrum<3> table = {400.0, 100.0, {1.0, 3.0, 2.0}};
    outputs.results[thread.x] =
        float4(sigmoid.at(wavelength), body.at(wavelength), daylight.at(wavelength), table.at(wavelength));
}

TabulatedSpectrum<TABLE_SAMPLES> readTable()
{
    TabulatedSpectrum<TABLE_SAMPLES> table;
    table.first = 360.0;
    table.spacing = 5.0;
    for (int index = 0; index < TABLE_SAMPLES; index++)
        table.samples[index] = inputs.table[index];
    return table;
}

[shader("compute")]
[numthreads(64, 1, 1)]
void reflectWithTable(uint3 thread : SV_DispatchThreadID)
{
    SceneColor.Domain domain = SceneColor.sampleDomain(inputs.numbers[thread.x]);
    SceneColor reflectance = SceneColor.evaluateReflectance(readTable(), domain);
    write(thread.x, reflectance.times(SceneColor.evaluate(inputs.second, domain)), domain);
}

[shader("compute")]
[numthreads(64, 1, 1)]
void emitWithTable(uint3 thread : SV_DispatchThreadID)
{
    SceneColor.Domain domain = SceneColor.sampleDomain(inputs.numbers[thread.x]);
    write(thread.x, SceneColor.evaluateEmission(readTable(), domain), domain);
}

[shader("compute")]
[numthreads(64, 1, 1)]
void emitWithTemperature(uint3 thread : SV_DispatchThreadID)
{
    SceneColor.Domain domain = SceneColor.sampleDomain(inputs.numbers[thread.x]);
    BlackbodySpectrum body = {inputs.second.rgb.w};
    write(thread.x, SceneColor.evaluateEmission(body, domain), domain);
}
"#,
        color: None,
    };

    struct Probe {
        context: GpuContext,
    }

    impl Probe {
        fn new() -> Self {
            Self { context: context() }
        }

        fn module(&self, color: ColorMode) -> Module {
            let kernel = KernelSource {
                color: Some(color),
                ..PROBE
            };
            self.context.load_kernel(&kernel, None).unwrap()
        }

        fn run(
            &self,
            color: ColorMode,
            entry_point: &str,
            records: [SpectrumRecord; 2],
            numbers: &[f32],
            table: &[f32],
        ) -> Vec<[f64; 4]> {
            let device = self.context.device();
            let outputs_for_each = if entry_point == "combine" { 8 } else { 1 };
            let table = Buffer::from_slice(device, table).unwrap();
            let results = Buffer::zeroed(device, numbers.len() * outputs_for_each).unwrap();
            let stored = Buffer::zeroed(device, 1).unwrap();
            let module = self.module(color);
            let buffers = [&results, &stored];
            self.dispatch(&module, entry_point, records, numbers, &table, buffers);
            let results = results.read().unwrap();
            results.iter().map(|it| it.map(f64::from)).collect()
        }

        fn dispatch(
            &self,
            module: &Module,
            entry_point: &str,
            [first, second]: [SpectrumRecord; 2],
            numbers: &[f32],
            table: &Buffer<f32>,
            [results, stored]: [&Buffer<[f32; 4]>; 2],
        ) {
            let numbers_buffer = Buffer::from_slice(self.context.device(), numbers).unwrap();
            module
                .kernel(entry_point)
                .unwrap()
                .call()
                .set("inputs.first.coefficients", first.coefficients)
                .set("inputs.first.rgb", first.rgb)
                .set("inputs.second.coefficients", second.coefficients)
                .set("inputs.second.rgb", second.rgb)
                .bind("inputs.numbers", &numbers_buffer)
                .bind("inputs.table", table)
                .bind("outputs.results", results)
                .bind("outputs.stored", stored)
                .dispatch([u32::try_from(numbers.len()).unwrap(), 1, 1])
                .unwrap();
        }

        fn mean(&self, color: ColorMode, records: [SpectrumRecord; 2]) -> [f64; 3] {
            mean(&self.run(color, "reflect", records, &even_numbers(), &[0.0]))
        }

        fn reflect(&self, color: ColorMode, table: &[f32], light: SpectrumRecord) -> [f64; 3] {
            let records = [reflectance([0.0; 3]), light];
            let numbers = even_numbers();
            mean(&self.run(color, "reflectWithTable", records, &numbers, table))
        }

        fn emit(&self, color: ColorMode, table: &[f32]) -> [f64; 3] {
            let records = [reflectance([0.0; 3]); 2];
            mean(&self.run(color, "emitWithTable", records, &even_numbers(), table))
        }
    }

    fn spectral(count: u32) -> ColorMode {
        ColorMode::Spectral {
            wavelengths: WavelengthCount::new(count).unwrap(),
        }
    }

    fn color([r, g, b]: [f32; 3]) -> Rgb {
        Rgb { r, g, b }
    }

    fn reflectance(rgb: [f32; 3]) -> SpectrumRecord {
        SpectrumRecord::reflectance(color(rgb)).unwrap()
    }

    fn light(rgb: [f32; 3]) -> SpectrumRecord {
        SpectrumRecord::emission(color(rgb), None).unwrap()
    }

    fn body(temperature: f32) -> SpectrumRecord {
        SpectrumRecord::emission(color([1.0; 3]), Some(temperature)).unwrap()
    }

    fn even_numbers() -> Vec<f32> {
        let count = f32::from(EVEN_SAMPLES);
        (0..EVEN_SAMPLES)
            .map(|index| (f32::from(index) + 0.5) / count)
            .collect()
    }

    fn random_numbers(count: usize) -> Vec<f32> {
        let mut state = 1_u32;
        std::iter::repeat_with(|| {
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let [_, middle, high, _] = (state ^ (state >> 16))
                .wrapping_mul(0x45D9_F3B1)
                .to_be_bytes();
            f32::from(u16::from_be_bytes([middle, high])) / 65_536.0
        })
        .take(count)
        .collect()
    }

    fn mean(results: &[[f64; 4]]) -> [f64; 3] {
        let count = f64::from(u32::try_from(results.len()).unwrap());
        [0, 1, 2].map(|index| results.iter().map(|it| it[index]).sum::<f64>() / count)
    }

    fn difference(actual: [f64; 3], expected: [f64; 3]) -> f64 {
        let pairs = actual.into_iter().zip(expected);
        pairs.map(|(a, b)| (a - b).abs()).fold(0.0, f64::max)
    }

    struct Largest {
        tolerance: f64,
        found: Option<(f64, String)>,
    }

    impl Largest {
        fn new(tolerance: f64) -> Self {
            Self {
                tolerance,
                found: None,
            }
        }

        fn add(&mut self, error: f64, case: impl FnOnce() -> String) {
            assert!(error.is_finite(), "{}", case());
            if self
                .found
                .as_ref()
                .is_none_or(|(largest, _)| error > *largest)
            {
                self.found = Some((error, case()));
            }
        }

        fn check(&self) {
            let (error, case) = self.found.as_ref().unwrap();
            let margin = self.tolerance / error;
            println!("largest error {error:e} for {case}, margin {margin}");
            assert!(error * 8.0 <= self.tolerance, "{error:e} for {case}");
        }
    }

    const COLORS: [[f32; 3]; 9] = [
        [0.0, 0.0, 0.0],
        [0.18, 0.18, 0.18],
        [1.0, 1.0, 1.0],
        [1.0, 0.0, 0.0],
        [0.0, 1.0, 0.0],
        [0.0, 0.0, 1.0],
        [0.8, 0.3, 0.1],
        [0.1, 0.6, 0.7],
        [0.5, 0.45, 0.9],
    ];

    fn modes() -> [ColorMode; 4] {
        [ColorMode::Rgb, spectral(1), spectral(4), spectral(8)]
    }

    #[test]
    fn gpu_colours_of_the_scene_return_to_the_same_values_in_both_builds() {
        let probe = Probe::new();
        let mut largest = Largest::new(1.0e-4);
        for mode in modes() {
            for rgb in COLORS {
                let expected = rgb.map(f64::from);
                let surface = probe.mean(mode, [reflectance(rgb), light([1.0; 3])]);
                largest.add(difference(surface, expected), || {
                    format!("{mode}, reflectance {rgb:?}")
                });
                let brighter = rgb.map(|component| 50.0 * component);
                let emitted = probe.mean(mode, [reflectance([1.0; 3]), light(brighter)]);
                let emitted = emitted.map(|component| component / 50.0);
                largest.add(difference(emitted, expected), || {
                    format!("{mode}, emission {brighter:?}")
                });
            }
        }
        largest.check();
    }

    #[test]
    fn gpu_lights_with_a_temperature_match_the_reference() {
        let probe = Probe::new();
        let mut largest = Largest::new(1.0e-4);
        for temperature in [1000.0, 1900.0, 2856.0, 6500.0, 20_000.0, f32::MAX] {
            let nanometres = f64::from(temperature);
            let planck = |nm: f64| {
                let exponent = 1.438_776_877e7 / (nm * nanometres);
                (830.0 / nm).powi(5) / exponent.exp_m1()
            };
            let luminance = reference::xyz(planck, 20)[1];
            let expected = reference::rgb(|nm| planck(nm) / luminance, 20);
            let records = [reflectance([1.0; 3]), body(temperature)];
            let found = probe.mean(spectral(4), records);
            largest.add(difference(found, expected), || format!("{temperature} K"));
            let found = probe.mean(ColorMode::Rgb, records);
            let expected = expected.map(|component| component.max(0.0));
            largest.add(difference(found, expected), || {
                format!("{temperature} K in RGB")
            });
        }
        largest.check();
    }

    #[test]
    fn gpu_equal_energy_is_not_neutral_and_daylight_is() {
        let probe = Probe::new();
        let mut largest = Largest::new(1.0e-4);
        let flat = [1.0; TABLE_SAMPLES];
        let expected = reference::rgb(|_| 1.0, 20);
        for mode in modes() {
            let equal_energy = probe.emit(mode, &flat);
            println!("{mode}, equal energy {equal_energy:?}");
            assert!(equal_energy[0] > 1.1 * equal_energy[1], "{equal_energy:?}");
            largest.add(difference(equal_energy, expected) / WIDTH, || {
                format!("{mode}, equal energy")
            });
            let daylight = probe.reflect(mode, &flat, light([1.0; 3]));
            largest.add(difference(daylight, [1.0; 3]), || {
                format!("{mode}, daylight")
            });
        }
        largest.check();
    }

    fn interpolated(table: &[f32], nm: f64) -> f64 {
        let mut intervals = table.windows(2).zip(0_u8..);
        let start = |interval: u8| 360.0 + 5.0 * f64::from(interval);
        let (pair, interval) = intervals.find(|&(_, it)| nm <= start(it) + 5.0).unwrap();
        let [low, high] = [pair[0], pair[1]].map(f64::from);
        low + (high - low) * (nm - start(interval)) / 5.0
    }

    fn band(centre: f64, width: f64) -> Vec<f32> {
        (0..95_u8)
            .map(|index| 360.0 + 5.0 * f64::from(index))
            .map(|nm| round((1.5 - (nm - centre).abs() / width).clamp(0.0, 1.0)))
            .collect()
    }

    fn mix_with_grey(table: &[f32]) -> Vec<f32> {
        table.iter().map(|value| 0.4 + 0.3 * value).collect()
    }

    #[test]
    fn gpu_spectra_of_a_node_have_the_colour_of_the_reference_in_every_build() {
        let probe = Probe::new();
        let mut largest = Largest::new(1.0e-4);
        let luminance = reference::xyz(daylight, 20)[1];
        for centre in [450.0, 540.0, 650.0] {
            let table = mix_with_grey(&band(centre, 40.0));
            let under_daylight = |nm| interpolated(&table, nm) * daylight(nm) / luminance;
            let reflected = reference::rgb(under_daylight, 20);
            let emitted = reference::rgb(|nm| interpolated(&table, nm), 20);
            println!("{centre} nm: {reflected:?} and {emitted:?}");
            assert!(difference([reflected[1]; 3], reflected) > 0.05);
            for mode in modes() {
                let found = probe.reflect(mode, &table, light([1.0; 3]));
                largest.add(difference(found, reflected), || {
                    format!("{mode}, reflectance at {centre} nm")
                });
                let found = probe.emit(mode, &table);
                largest.add(difference(found, emitted) / WIDTH, || {
                    format!("{mode}, emission at {centre} nm")
                });
            }
        }
        largest.check();

        let mut largest = Largest::new(2.0e-3);
        for temperature in [1900.0, 6500.0, 20_000.0] {
            let unit = 1.438_776_877e7 / f64::from(temperature);
            let body_at =
                |nm: f64| (830.0 / nm).powi(5) * (unit / 830.0).exp_m1() / (unit / nm).exp_m1();
            let expected = reference::rgb(body_at, 20);
            let scale = expected.into_iter().fold(0.0, f64::max);
            for mode in modes() {
                let records = [reflectance([0.0; 3]), body(temperature)];
                let numbers = even_numbers();
                let found = probe.run(mode, "emitWithTemperature", records, &numbers, &[0.0]);
                let expected = match mode {
                    ColorMode::Rgb => expected.map(|component| component.max(0.0)),
                    ColorMode::Spectral { .. } => expected,
                };
                largest.add(difference(mean(&found), expected) / scale, || {
                    format!("{mode}, {temperature} K")
                });
            }
        }
        largest.check();
    }

    #[test]
    fn gpu_rgb_build_limits_a_spectrum_outside_its_colours_and_the_spectral_build_does_not() {
        let probe = Probe::new();
        let mut largest = Largest::new(1.0e-4);
        let luminance = reference::xyz(daylight, 20)[1];
        let table = band(630.0, 60.0);
        let reflected =
            reference::rgb(|nm| interpolated(&table, nm) * daylight(nm) / luminance, 20);
        let emitted = reference::rgb(|nm| interpolated(&table, nm), 20);
        println!("reflectance {reflected:?}, emission {emitted:?}");
        assert!(reflected[0] > 1.01 && reflected[2] < -0.01 && emitted[2] < -1.0);

        let found = probe.reflect(spectral(4), &table, light([1.0; 3]));
        largest.add(difference(found, reflected), || "reflectance".to_owned());
        let found = probe.emit(spectral(4), &table);
        largest.add(difference(found, emitted) / WIDTH, || "emission".to_owned());
        let found = probe.reflect(ColorMode::Rgb, &table, light([1.0; 3]));
        let expected = reflected.map(|component| component.clamp(0.0, 1.0));
        largest.add(difference(found, expected), || "RGB reflectance".to_owned());
        let found = probe.emit(ColorMode::Rgb, &table);
        let expected = emitted.map(|component| component.max(0.0));
        largest.add(difference(found, expected) / WIDTH, || {
            "RGB emission".to_owned()
        });
        largest.check();
    }

    #[test]
    fn gpu_spectra_match_the_reference_at_every_wavelength() {
        let probe = Probe::new();
        let wavelengths: Vec<f32> = (0..=940_u16)
            .map(|step| 360.0 + 0.5 * f32::from(step))
            .collect();
        let luminance = reference::xyz(daylight, 100)[1];
        let mut largest = Largest::new(1.0e-4);
        for (rgb, temperature) in COLORS.into_iter().cycle().zip([
            150.0,
            500.0,
            1000.0,
            1900.0,
            6500.0,
            20_000.0,
            60_000.0,
            80_000.0,
            160_000.0,
            1.0e6,
            f32::MAX,
        ]) {
            let records = [reflectance(rgb), body(temperature)];
            let mode = ColorMode::Rgb;
            let found = probe.run(mode, "evaluateSpectra", records, &wavelengths, &[0.0]);
            for (values, nm) in found.iter().zip(&wavelengths) {
                let nm = f64::from(*nm);
                let sigmoid = sigmoid(records[0], nm);
                let unit = 1.438_776_877e7 / f64::from(temperature);
                let planck = (830.0 / nm).powi(5)
                    * (unit / 830.0 - unit / nm).exp()
                    * (-unit / 830.0).exp_m1()
                    / (-unit / nm).exp_m1();
                let table = match nm {
                    400.0..=500.0 => 1.0 + 2.0 * (nm - 400.0) / 100.0,
                    500.0..=600.0 => 3.0 - (nm - 500.0) / 100.0,
                    _ => 0.0,
                };
                for (index, (name, expected)) in [("sigmoid", sigmoid), ("blackbody", planck)]
                    .into_iter()
                    .enumerate()
                {
                    let error = (values[index] - expected).abs() / expected.max(1.0);
                    largest.add(error, || {
                        format!("{name} of {rgb:?}, {temperature} K, {nm} nm")
                    });
                }
                largest.add((values[3] - table).abs(), || format!("table at {nm} nm"));
                let error = (values[2] * luminance / daylight(nm) - 1.0).abs();
                largest.add(error, || format!("daylight at {nm} nm"));
            }
        }
        largest.check();
    }

    #[test]
    fn gpu_white_and_black_stay_between_zero_and_one() {
        let probe = Probe::new();
        let wavelengths: Vec<f32> = (0..=470_u16).map(|step| 360.0 + f32::from(step)).collect();
        for rgb in COLORS
            .into_iter()
            .chain([[1.0, 1.0, 0.0], [0.005, 0.0, 0.001]])
        {
            let records = [reflectance(rgb), body(6500.0)];
            let mode = ColorMode::Rgb;
            for values in probe.run(mode, "evaluateSpectra", records, &wavelengths, &[0.0]) {
                assert!((0.0..=1.0).contains(&values[0]), "{rgb:?}: {}", values[0]);
            }
        }
    }

    fn sigmoid(record: SpectrumRecord, nm: f64) -> f64 {
        let [square, linear, constant, _] = record.coefficients.map(f64::from);
        let position = (nm - 360.0) / 470.0;
        let x = (square * position + linear) * position + constant;
        0.5 + x / (2.0 * x.hypot(1.0))
    }

    fn daylight(nm: f64) -> f64 {
        let mut intervals = reference::DAYLIGHT.windows(2).zip(0_u8..);
        let start = |interval: u8| 360.0 + 5.0 * f64::from(interval);
        let (pair, interval) = intervals.find(|&(_, it)| nm <= start(it) + 5.0).unwrap();
        pair[0] + (pair[1] - pair[0]) * (nm - start(interval)) / 5.0
    }

    fn expected_estimate(count: u32, number: f64, value: impl Fn(u32, f64) -> f64) -> [f64; 3] {
        let mut sum = [0.0; 3];
        for index in 0..count {
            let nm = wavelength(count, number, index);
            let weight = value(index, nm) * 470.0 / f64::from(count);
            for (sum, response) in sum.iter_mut().zip(reference::matching(nm)) {
                *sum += weight * response;
            }
        }
        reference::to_rgb(sum)
    }

    fn wavelength(count: u32, number: f64, index: u32) -> f64 {
        360.0 + 470.0 * (number + f64::from(index) / f64::from(count)).fract()
    }

    #[test]
    fn gpu_operations_act_on_each_wavelength() {
        let probe = Probe::new();
        let (first, second) = ([0.8, 0.3, 0.1], [0.2, 0.5, 0.6]);
        let records = [reflectance(first), reflectance(second)];
        let numbers = [
            &[0.0, 0.249, 0.5, 1.0 - f32::EPSILON / 2.0],
            &random_numbers(60)[..],
        ];
        let numbers = numbers.concat();
        let mut largest = Largest::new(1.0e-4);
        for count in 1..=LARGEST_COUNT {
            let found = probe.run(spectral(count), "combine", records, &numbers, &[0.0]);
            for (values, &number) in found.as_chunks::<8>().0.iter().zip(&numbers) {
                let number = f64::from(number);
                let first = |nm| sigmoid(records[0], nm);
                let second = |nm| sigmoid(records[1], nm);
                let hero = |index, nm| if index == 0 { first(nm) } else { 0.0 };
                let expected = [
                    expected_estimate(count, number, |_, nm| first(nm) + second(nm)),
                    expected_estimate(count, number, |_, nm| first(nm) * second(nm)),
                    expected_estimate(count, number, |_, nm| first(nm) / second(nm)),
                    expected_estimate(count, number, |_, nm| 3.0 * first(nm)),
                    expected_estimate(count, number, |_, _| 0.75),
                    expected_estimate(count, number, hero),
                    expected_estimate(count, number, |_, nm| {
                        (2.0 * first(nm) - 0.5).clamp(0.0, 1.0)
                    }),
                ];
                for (operation, (values, expected)) in values.iter().zip(expected).enumerate() {
                    let error = difference([values[0], values[1], values[2]], expected) / 470.0;
                    largest.add(error, || {
                        format!("operation {operation}, {count} wavelengths, {number}")
                    });
                }
                let all = (0..count).map(|index| first(wavelength(count, number, index)));
                let mean = all.sum::<f64>() / f64::from(count);
                let hero = first(wavelength(count, number, 0));
                let expected = [hero, mean, hero / f64::from(count)];
                let error = difference([values[7][0], values[7][1], values[7][2]], expected);
                largest.add(error, || format!("hero and mean, {count} wavelengths"));
            }
        }
        largest.check();

        let found = probe.run(ColorMode::Rgb, "combine", records, &[0.5], &[0.0]);
        let mut largest = Largest::new(4.0e-6);
        let of = |value: fn(f64, f64) -> f64| {
            [0, 1, 2].map(|index| value(f64::from(first[index]), f64::from(second[index])))
        };
        for (values, expected) in found.iter().zip([
            of(|a, b| a + b),
            of(|a, b| a * b),
            of(|a, b| a / b),
            of(|a, _| 3.0 * a),
            [0.75; 3],
            of(|a, _| a),
            [1.0, 0.1, 0.0],
            [0.8, 0.4, 0.4],
        ]) {
            let error = difference([values[0], values[1], values[2]], expected);
            largest.add(error, || format!("RGB {expected:?}"));
        }
        largest.check();
    }

    #[test]
    fn gpu_colours_survive_a_buffer_in_the_smallest_number_of_elements() {
        let probe = Probe::new();
        let device = probe.context.device();
        let numbers = random_numbers(200);
        let table = Buffer::from_slice(device, &[0.0]).unwrap();
        let counts = (1..=LARGEST_COUNT).map(|count| (spectral(count), count));
        let modes = std::iter::once((ColorMode::Rgb, 3)).chain(counts);
        let colors = [[0.8, 0.3, 0.1], [0.1, 0.8, 0.3], [0.3, 0.1, 0.8]];
        for ((mode, count), rgb) in modes.flat_map(|mode| colors.map(|rgb| (mode, rgb))) {
            let records = [reflectance(rgb); 2];
            let elements = usize::try_from(count.div_ceil(4)).unwrap();
            let stored = Buffer::<[f32; 4]>::zeroed(device, elements * numbers.len()).unwrap();
            let results = Buffer::<[f32; 4]>::zeroed(device, 2 * numbers.len()).unwrap();
            let module = probe.module(mode);
            for entry_point in ["store", "load"] {
                let buffers = [&results, &stored];
                probe.dispatch(&module, entry_point, records, &numbers, &table, buffers);
            }
            let results = results.read().unwrap();
            for (pair, &number) in results.as_chunks::<2>().0.iter().zip(&numbers) {
                let [original, loaded] = pair.map(|it| it.map(f32::to_bits));
                assert_eq!(original, loaded, "{mode}, {number}");
                let values = (0..count).map(|index| match mode {
                    ColorMode::Rgb => f64::from(rgb[usize::try_from(index).unwrap()]),
                    ColorMode::Spectral { .. } => {
                        sigmoid(records[0], wavelength(count, number.into(), index))
                    }
                });
                let largest = values.fold(0.0, f64::max);
                let error = (f64::from(pair[0][3]) - largest).abs();
                assert!(error < 1.0e-5, "{mode}, {number}: {error:e}");
            }
        }
    }

    #[test]
    fn gpu_random_wavelengths_agree_for_every_count_with_and_without_dispersion() {
        const LIMIT: f64 = 4.5;
        let probe = Probe::new();
        let rgb = [0.8, 0.3, 0.1];
        let records = [reflectance(rgb), light([1.0; 3])];
        let numbers = random_numbers(40_000);
        let mut noise = Vec::new();
        for entry_point in ["reflect", "reflectAfterDispersion"] {
            for count in [1, 4, 8] {
                let results = probe.run(spectral(count), entry_point, records, &numbers, &[0.0]);
                let found = mean(&results);
                let deviations = [0, 1, 2].map(|index| {
                    let squares = results.iter().map(|it| (it[index] - found[index]).powi(2));
                    let samples = f64::from(u32::try_from(results.len()).unwrap());
                    (squares.sum::<f64>() / samples / samples).sqrt()
                });
                println!("{entry_point}, {count}: {found:?} +- {deviations:?}");
                for index in 0..3 {
                    let error = (found[index] - f64::from(rgb[index])).abs();
                    assert!(
                        error <= LIMIT * deviations[index],
                        "{entry_point}, {count}: {found:?} +- {deviations:?}"
                    );
                }
                noise.push(deviations[1]);
            }
        }
        assert!(
            noise[1] < 0.5 * noise[0] && noise[2] < 0.5 * noise[1],
            "{noise:?}"
        );
        for dispersed in &noise[3..] {
            assert!((dispersed / noise[0] - 1.0).abs() < 1.0e-3, "{noise:?}");
        }
    }

    #[test]
    fn gpu_both_builds_agree_unless_two_colours_multiply() {
        let probe = Probe::new();
        let mut largest = Largest::new(1.0e-4);
        let both = |records| [ColorMode::Rgb, spectral(4)].map(|mode| probe.mean(mode, records));
        let (surface, lamp) = ([0.8, 0.3, 0.1], [0.2, 0.5, 0.9]);
        for (surface, lamp) in [(surface, [0.7; 3]), ([0.4; 3], lamp)] {
            let [rgb, spectral] = both([reflectance(surface), light(lamp)]);
            largest.add(difference(rgb, spectral), || {
                format!("{surface:?} {lamp:?}")
            });
        }
        largest.check();
        let [rgb, spectral] = both([reflectance(surface), light(lamp)]);
        println!("a colour on a colour: {rgb:?} and {spectral:?}");
        assert!(difference(rgb, spectral) > 0.01);
    }

    fn hat_integrals() -> Vec<[f64; 3]> {
        const STEPS: u32 = 50;
        let mut integrals = vec![[0.0; 3]; TABLE_SAMPLES];
        for (interval, pair) in reference::DAYLIGHT.windows(2).enumerate() {
            for step in 0..STEPS {
                let fraction = (f64::from(step) + 0.5) / f64::from(STEPS);
                let start = f64::from(u32::try_from(interval).unwrap());
                let nm = 360.0 + 5.0 * (start + fraction);
                let power = pair[0] + (pair[1] - pair[0]) * fraction;
                for (component, response) in reference::matching(nm).into_iter().enumerate() {
                    integrals[interval][component] += response * power * (1.0 - fraction);
                    integrals[interval + 1][component] += response * power * fraction;
                }
            }
        }
        integrals
    }

    fn metameric_tables() -> [Vec<f32>; 2] {
        let mut basis: Vec<Vec<f64>> = Vec::new();
        let integrals = hat_integrals();
        let remove = |vector: &mut Vec<f64>, basis: &[Vec<f64>]| {
            for other in basis {
                let product: f64 = vector.iter().zip(other).map(|(a, b)| a * b).sum();
                for (value, other) in vector.iter_mut().zip(other) {
                    *value -= product * other;
                }
            }
        };
        for component in 0..3 {
            let mut row: Vec<f64> = integrals.iter().map(|it| it[component]).collect();
            remove(&mut row, &basis);
            let length = row.iter().map(|value| value * value).sum::<f64>().sqrt();
            basis.push(row.iter().map(|value| value / length).collect());
        }
        let mut change: Vec<f64> = (0..95_u8)
            .map(|index| (f64::from(index) * 0.2).sin())
            .collect();
        remove(&mut change, &basis);
        remove(&mut change, &basis);
        let largest = change
            .iter()
            .fold(0.0_f64, |largest, it| largest.max(it.abs()));
        [-0.45, 0.45].map(|amount| {
            let values = change.iter().map(|value| 0.5 + amount * value / largest);
            values.map(round).collect()
        })
    }

    #[test]
    fn gpu_metameric_reflectances_match_under_daylight_and_differ_under_a_warm_light() {
        let probe = Probe::new();
        let tables = metameric_tables();
        let under =
            |light| [0, 1].map(|index: usize| probe.reflect(spectral(4), &tables[index], light));

        let mut largest = Largest::new(1.0e-4);
        let [first, second] = under(light([1.0; 3]));
        println!("under daylight {first:?} and {second:?}");
        largest.add(difference(first, second), || "daylight".to_owned());
        largest.check();
        let [first, second] = under(body(2000.0));
        println!("at 2000 K {first:?} and {second:?}");
        assert!(difference(first, second) > 0.02);
    }
}
