use slango::{Buffer, Call, Module};

use super::albedo::{AlbedoBuffers, SpecularAlbedo};
use super::color::ColorMode;
use super::light::{LightBuffers, LightTable};
use super::progress::Stop;
use super::target::{PIXEL_BYTES, THREAD_GROUP_SIDE};
use super::upload::Memory;
use super::view::PathTracingSettings;
use super::{Accumulation, PASS, Pass, gpu_failure};
use crate::Result;
use crate::gpu::kernel::KernelSource;

const WAVELENGTHS_IN_AN_ELEMENT: u32 = 4;
const COUNTERS: u32 = 3;
const QUEUES: u64 = 3;

const LIGHT_SAMPLING: u32 = 1;
const BSDF_SAMPLING: u32 = 2;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Techniques {
    Both,
    #[cfg(test)]
    Lights,
    #[cfg(test)]
    Surfaces,
}

impl Techniques {
    fn mask(self) -> u32 {
        match self {
            Self::Both => LIGHT_SAMPLING | BSDF_SAMPLING,
            #[cfg(test)]
            Self::Lights => LIGHT_SAMPLING,
            #[cfg(test)]
            Self::Surfaces => BSDF_SAMPLING,
        }
    }
}

pub(super) fn shader_constants() -> String {
    format!(
        "public static const uint LIGHT_SAMPLING = {LIGHT_SAMPLING};\npublic static const uint BSDF_SAMPLING = {BSDF_SAMPLING};\n"
    )
}

const BODY: &str = r#"
export struct SceneBsdf : ISceneBsdf = DefaultBsdf;

ParameterBlock<PathInputs> inputs;
ParameterBlock<PathOutputs> outputs;

[shader("compute")]
[numthreads(1, 1, 1)]
void reset()
{
    resetStage(inputs.settings, outputs.path);
}

[shader("compute")]
[numthreads(8, 8, 1)]
void generate(uint3 thread : SV_DispatchThreadID)
{
    generateStage(inputs.frame, inputs.settings, outputs.path, thread.xy);
}

[shader("compute")]
[numthreads(8, 8, 1)]
void intersect(uint3 group : SV_GroupID, uint thread : SV_GroupIndex)
{
    RayQueryTracer tracer = { inputs.scene };
    intersectStage(
        inputs.frame.camera,
        tracer,
        inputs.scene,
        inputs.frame,
        inputs.lights,
        inputs.settings,
        outputs.path,
        inputs.settings.threadIndex(group.xy, thread));
}

[shader("compute")]
[numthreads(8, 8, 1)]
void shade(uint3 group : SV_GroupID, uint thread : SV_GroupIndex)
{
    shadeStage(
        inputs.scene,
        inputs.frame,
        inputs.lights,
        inputs.albedo,
        inputs.settings,
        outputs.path,
        inputs.settings.threadIndex(group.xy, thread));
}

[shader("compute")]
[numthreads(8, 8, 1)]
void shadow(uint3 group : SV_GroupID, uint thread : SV_GroupIndex)
{
    RayQueryTracer tracer = { inputs.scene };
    shadowStage(tracer, outputs.path, inputs.settings.threadIndex(group.xy, thread));
}

[shader("compute")]
[numthreads(8, 8, 1)]
void accumulate(uint3 thread : SV_DispatchThreadID)
{
    accumulateStage(inputs.frame, outputs.path, outputs.film, thread.xy);
}
"#;

pub(crate) const fn path(color: ColorMode) -> KernelSource {
    KernelSource {
        file: "path.slang",
        body: BODY,
        color: Some(color),
    }
}

pub(super) struct PathTracer {
    settings: PathTracingSettings,
    pub(super) techniques: Techniques,
    lights: LightBuffers,
    albedo: AlbedoBuffers,
    medium: Buffer<u32>,
    has_glass: bool,
    origin: Buffer<[f32; 4]>,
    direction: Buffer<[f32; 4]>,
    hit: Buffer<[u32; 4]>,
    throughput: Buffer<[f32; 4]>,
    ratio: Buffer<[f32; 4]>,
    light_ratio: Buffer<[f32; 4]>,
    radiance: Buffer<[f32; 4]>,
    shadow_origin: Buffer<[f32; 4]>,
    shadow_direction: Buffer<[f32; 4]>,
    shadow_light: Buffer<[f32; 4]>,
    path_queues: [Buffer<u32>; 2],
    shadow_queue: Buffer<u32>,
    counters: Buffer<u32>,
}

#[derive(Clone, Copy)]
struct Step {
    depth: u32,
    queue: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stage {
    Reset,
    Generate,
    Intersect,
    Shade,
    Shadow,
    Accumulate,
}

impl Stage {
    fn name(self) -> &'static str {
        match self {
            Self::Reset => "reset",
            Self::Generate => "generate",
            Self::Intersect => "intersect",
            Self::Shade => "shade",
            Self::Shadow => "shadow",
            Self::Accumulate => "accumulate",
        }
    }
}

impl PathTracer {
    pub(super) fn byte_count(color: ColorMode, pixel_count: u32, has_glass: bool) -> u64 {
        let vectors = 5 + 5 * u64::from(elements(color));
        let words = QUEUES + u64::from(has_glass);
        u64::from(pixel_count) * (vectors * PIXEL_BYTES + words * 4)
    }

    pub(super) fn new(
        settings: PathTracingSettings,
        lights: &LightTable,
        pixel_count: u32,
        has_glass: bool,
        memory: &Memory<'_>,
    ) -> Result<Self> {
        let vectors = || memory.film(pixel_count);
        let colors = || memory.film_of(pixel_count, elements(settings.color));
        let queue = || memory.film(pixel_count);
        Ok(Self {
            settings,
            techniques: Techniques::Both,
            lights: lights.upload(memory)?,
            albedo: SpecularAlbedo::load(has_glass).upload(memory)?,
            medium: memory.film(if has_glass { pixel_count } else { 1 })?,
            has_glass,
            origin: vectors()?,
            direction: vectors()?,
            hit: memory.film(pixel_count)?,
            throughput: colors()?,
            ratio: colors()?,
            light_ratio: colors()?,
            radiance: colors()?,
            shadow_origin: vectors()?,
            shadow_direction: vectors()?,
            shadow_light: colors()?,
            path_queues: [queue()?, queue()?],
            shadow_queue: queue()?,
            counters: memory.film(COUNTERS)?,
        })
    }

    pub(super) fn settings(&self) -> PathTracingSettings {
        self.settings
    }

    pub(super) fn run<'a>(
        &'a self,
        module: &Module,
        pass: &Pass<'a>,
        accumulation: &'a Accumulation,
    ) -> std::result::Result<(), Stop> {
        let run = |stage, step| self.dispatch(module, pass, accumulation, stage, step);
        let first = Step { depth: 0, queue: 1 };
        run(Stage::Reset, first)?;
        run(Stage::Generate, first)?;
        let mut queue = 0;
        for depth in 0..self.settings.max_depth {
            let step = Step { depth, queue };
            run(Stage::Reset, step)?;
            run(Stage::Intersect, step)?;
            run(Stage::Shade, step)?;
            run(Stage::Shadow, step)?;
            queue = 1 - queue;
        }
        let last = Step {
            depth: self.settings.max_depth,
            queue,
        };
        run(Stage::Intersect, last)?;
        run(Stage::Accumulate, last)
    }

    fn dispatch<'a>(
        &'a self,
        module: &Module,
        pass: &Pass<'a>,
        accumulation: &'a Accumulation,
        stage: Stage,
        step: Step,
    ) -> std::result::Result<(), Stop> {
        pass.check_cancelled()?;
        let failed = |error: slango::Error| gpu_failure(PASS, &error);
        let [across, down] = pass.size().map(|side| side.div_ceil(THREAD_GROUP_SIDE));
        let mut call = module.kernel(stage.name()).map_err(failed)?.call();
        self.bind(&mut call, step);
        match stage {
            Stage::Reset => {}
            Stage::Generate => pass.set_frame(&mut call),
            Stage::Intersect => {
                pass.bind_scene(&mut call);
                self.lights.bind(&mut call);
            }
            Stage::Shade => {
                pass.bind_scene(&mut call);
                self.lights.bind(&mut call);
                self.albedo.bind(&mut call);
            }
            Stage::Shadow => pass.scene.bind(&mut call),
            Stage::Accumulate => {
                pass.set_frame(&mut call);
                pass.bind_film(&mut call, accumulation);
            }
        }
        if stage != Stage::Accumulate {
            let sample = accumulation.sample_id(pass.sample);
            sample.set(&mut call, "inputs.settings.sample");
            call.set("inputs.settings.depth", step.depth)
                .set("inputs.settings.queue", u32::from(step.queue == 1))
                .set("inputs.settings.techniques", self.techniques.mask())
                .set("inputs.settings.groupsAcross", across)
                .set("inputs.settings.hasGlass", u32::from(self.has_glass));
        }
        let groups = match stage {
            Stage::Reset => [1, 1, 1],
            _ => [across, down, 1],
        };
        call.dispatch_groups(groups).map_err(failed)?;
        Ok(())
    }

    fn bind<'a>(&'a self, call: &mut Call<'a>, step: Step) {
        call.bind("outputs.path.origin", &self.origin)
            .bind("outputs.path.direction", &self.direction)
            .bind("outputs.path.hit", &self.hit)
            .bind("outputs.path.throughput", &self.throughput)
            .bind("outputs.path.ratio", &self.ratio)
            .bind("outputs.path.lightRatio", &self.light_ratio)
            .bind("outputs.path.radiance", &self.radiance)
            .bind("outputs.path.shadowOrigin", &self.shadow_origin)
            .bind("outputs.path.shadowDirection", &self.shadow_direction)
            .bind("outputs.path.shadowLight", &self.shadow_light)
            .bind("outputs.path.pathQueue", &self.path_queues[step.queue])
            .bind(
                "outputs.path.nextPathQueue",
                &self.path_queues[1 - step.queue],
            )
            .bind("outputs.path.shadowQueue", &self.shadow_queue)
            .bind("outputs.path.counters", &self.counters)
            .bind("outputs.path.medium", &self.medium);
    }
}

fn elements(color: ColorMode) -> u32 {
    match color {
        ColorMode::Rgb => 1,
        ColorMode::Spectral { wavelengths } => {
            wavelengths.get().div_ceil(WAVELENGTHS_IN_AN_ELEMENT)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::PathTracer;
    use crate::render::{ColorMode, WavelengthCount};

    #[test]
    fn byte_count_grows_with_the_wavelengths_in_steps_of_four() {
        let spectral = |count| ColorMode::Spectral {
            wavelengths: WavelengthCount::new(count).unwrap(),
        };
        for (color, bytes) in [
            (ColorMode::Rgb, 172),
            (spectral(1), 172),
            (spectral(4), 172),
            (spectral(5), 252),
            (spectral(8), 252),
        ] {
            let byte_count = |has_glass| PathTracer::byte_count(color, 1000, has_glass);
            assert_eq!(byte_count(false), 1000 * bytes, "{color}");
            assert_eq!(byte_count(true), 1000 * (bytes + 4), "{color}");
        }
    }
}
