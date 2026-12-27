use std::io::{self, IsTerminal as _};
use std::num::NonZeroU32;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Instant;

use clap::Args;
use soma_render::gpu::{AdapterKind, GpuContext, GpuOptions};
use soma_render::output::{ImagerSettings, PreviewSource, check_output_path, write_exr, write_png};
use soma_render::render::{
    Channel, DebugSettings, FilmSettings, Kernel, MaterialOverride, PassStatus, Region, Render,
    RenderTarget, SamplingSettings, SolidColoring, View, Warning, WireframeBackground,
};
use soma_render::scene::{CameraId, Scene};

use crate::interrupt::{INTERRUPTED, Interrupts};
use crate::kernel::{KernelArguments, needs_path_tracer};
use crate::progress::ProgressOutput;
use crate::scene::SceneArguments;
use crate::{Failure, ignore_failure, named, note};

#[derive(Args)]
pub(crate) struct RenderArguments {
    #[command(flatten)]
    scene: SceneArguments,
    /// The EXR file to write, which replaces an existing file
    #[arg(long, value_name = "FILE")]
    output: PathBuf,
    /// An additional PNG file, which shows the colours of the image, or the channel that `--view` names
    #[arg(long, value_name = "FILE")]
    preview: Option<PathBuf>,
    /// The brightness of the preview in stops, where each stop doubles it [default: 0]
    #[arg(
        long,
        value_name = "STOPS",
        requires = "preview",
        allow_negative_numbers = true,
        value_parser = parse_exposure
    )]
    exposure: Option<f32>,
    #[command(flatten)]
    kernel: KernelArguments,
    /// The largest number of surfaces that scatter the light on its way to the camera. The light of longer paths is missing, so the image is darker than it should be [default: 8]
    #[arg(long, value_name = "N")]
    max_depth: Option<u32>,
    /// What the debug kernel shows, which is a colour image or one channel [default: solid]
    #[arg(long, value_name = "NAME", value_parser = named(view_names()))]
    view: Option<ViewName>,
    /// What gives each surface its colour in the solid view, also behind a wireframe [default: material]
    #[arg(long, value_name = "NAME", value_parser = named(SOLID_COLORS))]
    solid_color: Option<SolidColoring>,
    /// What is behind the lines of the wireframe [default: solid]
    #[arg(long, value_name = "NAME", value_parser = named(LINE_BACKGROUNDS))]
    wireframe_over: Option<LineBackground>,
    /// The length of the rays of the occlusion view in scene units [default: a tenth of the diagonal of the scene]
    #[arg(long, value_name = "X", value_parser = parse_distance)]
    occlusion_distance: Option<f32>,
    /// The channels to write in addition, separated by commas. The debug kernel does not have `invalid`, `samples`, and `variance`, and `variance` changes the samples of the image
    #[arg(
        long,
        value_name = "NAMES",
        value_delimiter = ',',
        value_parser = named(channel_names())
    )]
    aov: Vec<Channel>,
    /// The number of random samples of each pixel in a colour image [default: 64]
    #[arg(long, value_name = "N")]
    samples: Option<NonZeroU32>,
    /// The number that selects the random samples [default: 0]
    #[arg(long, value_name = "N")]
    seed: Option<u32>,
    /// The prim path of the camera, which is needed when the scene has several
    #[arg(long, value_name = "NAME")]
    camera: Option<String>,
    /// The width and the height of the image in pixels
    #[arg(long, value_name = "WxH", default_value = "1280x720", value_parser = parse_resolution)]
    resolution: [NonZeroU32; 2],
    /// The part of the image to render, as the pixels to its left and above it, its width, and its height [default: the whole image]
    #[arg(long, value_name = "X,Y,W,H", value_parser = parse_region)]
    region: Option<Region>,
    /// A part of the name of the GPU to use, as `soma devices` prints it without the mark ` (software renderer)`
    #[arg(long, value_name = "TEXT")]
    adapter: Option<String>,
}

#[derive(Clone, Copy)]
enum ViewName {
    Solid,
    Wireframe,
    Occlusion,
    Channel(Channel),
}

#[derive(Clone, Copy)]
enum LineBackground {
    Solid,
    None,
}

const SOLID_COLORS: [(&str, SolidColoring); 4] = [
    ("material", SolidColoring::Material),
    ("object", SolidColoring::Object),
    ("random", SolidColoring::Random),
    ("texture", SolidColoring::Texture),
];

const LINE_BACKGROUNDS: [(&str, LineBackground); 2] = [
    ("solid", LineBackground::Solid),
    ("none", LineBackground::None),
];

fn channel_names() -> impl Iterator<Item = (&'static str, Channel)> {
    Channel::ALL
        .iter()
        .map(|&channel| (channel.name(), channel))
}

fn view_names() -> impl Iterator<Item = (&'static str, ViewName)> {
    let images = [
        ("solid", ViewName::Solid),
        ("wireframe", ViewName::Wireframe),
        ("occlusion", ViewName::Occlusion),
    ];
    let channels = channel_names()
        .filter(|(_, channel)| !channel.needs_path_tracer())
        .map(|(name, channel)| (name, ViewName::Channel(channel)));
    images.into_iter().chain(channels)
}

fn parse_exposure(text: &str) -> Result<f32, &'static str> {
    let value = text.parse().ok().filter(|value: &f32| value.is_finite());
    value.ok_or("it is not a finite number")
}

fn parse_distance(text: &str) -> Result<f32, String> {
    let distance = text
        .parse()
        .map_err(|error: std::num::ParseFloatError| error.to_string())?;
    let view = View::Occlusion {
        distance: Some(distance),
    };
    view.check().map_err(|error| error.to_string())?;
    Ok(distance)
}

fn parse_resolution(text: &str) -> Result<[NonZeroU32; 2], &'static str> {
    let side = |side: &str| side.parse::<NonZeroU32>().ok();
    text.split_once('x')
        .and_then(|(width, height)| Some([side(width)?, side(height)?]))
        .ok_or("it is not two whole numbers above zero, such as 1280x720")
}

fn parse_region(text: &str) -> Result<Region, &'static str> {
    let offset = |part: &str| part.parse::<u32>().ok();
    let side = |part: &str| part.parse::<NonZeroU32>().ok();
    let region = |parts: &[&str]| match *parts {
        [left, top, width, height] => Some(Region {
            offset: [offset(left)?, offset(top)?],
            size: [side(width)?, side(height)?],
        }),
        _ => None,
    };
    let parts: Vec<&str> = text.split(',').collect();
    region(&parts).ok_or(
        "it is not four whole numbers, such as 0,0,640,360, with a width and a height above zero",
    )
}

pub(crate) fn render(
    arguments: RenderArguments,
    interrupts: &Interrupts,
) -> Result<ExitCode, Failure> {
    let film = film_settings(&arguments);
    film.check().map_err(Failure::Renderer)?;
    let sampling = sampling_settings(&arguments);
    sampling.check().map_err(Failure::Renderer)?;
    let kernel = kernel(&arguments)?;
    check_outputs(&arguments.output, arguments.preview.as_deref())?;
    let nodes = arguments.scene.nodes()?;
    let scene = arguments.scene.read()?;

    let mut imager = ImagerSettings::default();
    imager.exposure = arguments.exposure.unwrap_or(imager.exposure);
    let mut target = RenderTarget::new(find_camera(&scene, arguments.camera.as_deref())?);
    target.film = film;
    target.kernel = kernel;
    target.sampling = sampling;
    target.aovs = arguments.aov;
    if arguments.scene.replaces_materials() {
        target.material_override = MaterialOverride::Default;
    }

    let context = open_gpu(arguments.adapter)?;
    let mut render = Render::new(&context, &scene, &target, &nodes).map_err(Failure::Renderer)?;
    let known = render.warnings().len();
    render.warnings().iter().for_each(show_warning);
    let samples = render_passes(&mut render, interrupts)?;
    render.warnings().iter().skip(known).for_each(show_warning);
    let status = if interrupts.token().is_cancelled() {
        ExitCode::from(INTERRUPTED)
    } else {
        ExitCode::SUCCESS
    };
    if samples == 0 {
        note("interrupted before the first pass was complete, so no image was written");
        return Ok(status);
    }
    let image = render.read_image().map_err(Failure::Renderer)?;
    write_exr(&arguments.output, &image).map_err(Failure::Renderer)?;
    if let Some(path) = arguments.preview {
        let source = preview_source(kernel, imager);
        write_png(path, &image, source).map_err(|error| Failure::Preview {
            output: arguments.output,
            error,
        })?;
    }
    Ok(status)
}

pub(crate) fn show_warning(warning: &Warning) {
    note(&format!("warning: {warning}"));
    if *warning == Warning::NoLight {
        note("hint: `--kernel debug` shows the surfaces of a scene without light");
    }
}

fn render_passes(render: &mut Render<'_>, interrupts: &Interrupts) -> Result<u32, Failure> {
    let total = render.pass_count().get();
    let stderr = io::stderr();
    let progress = ProgressOutput::new(&stderr, stderr.is_terminal(), total);
    interrupts.start_render();
    let complete = follow_passes(progress, || render.render_pass(interrupts.token()))
        .map_err(Failure::Renderer)?;
    if complete > 0 && complete < total {
        note(&format!(
            "interrupted, writing the image with {complete} of {total} samples"
        ));
    }
    Ok(complete)
}

fn follow_passes<W: io::Write, E>(
    mut progress: ProgressOutput<W>,
    mut render_pass: impl FnMut() -> Result<PassStatus, E>,
) -> Result<u32, E> {
    let start = Instant::now();
    let mut complete = 0;
    ignore_failure(progress.start());
    let result = loop {
        match render_pass() {
            Ok(PassStatus::Added { samples }) => {
                complete = samples;
                ignore_failure(progress.update(samples, start.elapsed()));
            }
            Ok(_) => break Ok(()),
            Err(error) => break Err(error),
        }
    };
    ignore_failure(progress.finish(complete, start.elapsed()));
    result.map(|()| complete)
}

fn film_settings(arguments: &RenderArguments) -> FilmSettings {
    let mut film = FilmSettings::default();
    film.resolution = arguments.resolution;
    film.region = arguments.region;
    film
}

fn sampling_settings(arguments: &RenderArguments) -> SamplingSettings {
    let mut sampling = SamplingSettings::default();
    sampling.samples = arguments.samples.unwrap_or(sampling.samples);
    sampling.seed = arguments.seed.unwrap_or(sampling.seed);
    sampling
}

fn kernel(arguments: &RenderArguments) -> Result<Kernel, Failure> {
    let Kernel::PathTracing(mut settings) = arguments.kernel.kernel()? else {
        if arguments.max_depth.is_some() {
            return Err(needs_path_tracer("--max-depth"));
        }
        let mut channels = arguments.aov.iter();
        return match channels.find(|channel| channel.needs_path_tracer()) {
            Some(channel) => Err(needs_path_tracer(&format!("--aov {channel}"))),
            None => Ok(view(arguments)?.into()),
        };
    };
    let mut options = given_options(arguments);
    let option = options.find(|option| !SAMPLING_OPTIONS.contains(option));
    let view = arguments.view.map(|_| "--view");
    if let Some(name) = view.or_else(|| option.map(ViewOption::name)) {
        return Err(Failure::Usage(format!(
            "{name} belongs to the debug kernel, so add `--kernel debug` to use it"
        )));
    }
    settings.max_depth = arguments.max_depth.unwrap_or(settings.max_depth);
    settings.check().map_err(Failure::Renderer)?;
    Ok(settings.into())
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ViewOption {
    SolidColor,
    WireframeOver,
    OcclusionDistance,
    Samples,
    Seed,
    Exposure,
}

const SAMPLING_OPTIONS: [ViewOption; 3] =
    [ViewOption::Samples, ViewOption::Seed, ViewOption::Exposure];

impl ViewOption {
    fn name(self) -> &'static str {
        match self {
            Self::SolidColor => "--solid-color",
            Self::WireframeOver => "--wireframe-over",
            Self::OcclusionDistance => "--occlusion-distance",
            Self::Samples => "--samples",
            Self::Seed => "--seed",
            Self::Exposure => "--exposure",
        }
    }

    fn is_used_by(self, view: View) -> bool {
        match self {
            Self::SolidColor => matches!(
                view,
                View::Solid { .. }
                    | View::Wireframe {
                        background: WireframeBackground::Solid(_)
                    }
            ),
            Self::WireframeOver => matches!(view, View::Wireframe { .. }),
            Self::OcclusionDistance => matches!(view, View::Occlusion { .. }),
            Self::Samples | Self::Seed | Self::Exposure => !matches!(view, View::Channel(_)),
        }
    }

    fn need(self) -> &'static str {
        match self {
            Self::SolidColor => "needs `--view solid`, or `--view wireframe` over the solid view",
            Self::WireframeOver => "needs `--view wireframe`",
            Self::OcclusionDistance => "needs `--view occlusion`",
            Self::Samples | Self::Seed | Self::Exposure => {
                "has no effect on a channel, so --view has to name a colour image"
            }
        }
    }
}

fn given_options(arguments: &RenderArguments) -> impl Iterator<Item = ViewOption> {
    [
        (ViewOption::SolidColor, arguments.solid_color.is_some()),
        (
            ViewOption::WireframeOver,
            arguments.wireframe_over.is_some(),
        ),
        (
            ViewOption::OcclusionDistance,
            arguments.occlusion_distance.is_some(),
        ),
        (ViewOption::Samples, arguments.samples.is_some()),
        (ViewOption::Seed, arguments.seed.is_some()),
        (ViewOption::Exposure, arguments.exposure.is_some()),
    ]
    .into_iter()
    .filter_map(|(option, is_given)| is_given.then_some(option))
}

fn view(arguments: &RenderArguments) -> Result<View, Failure> {
    let coloring = arguments.solid_color.unwrap_or_default();
    let view = match arguments.view.unwrap_or(ViewName::Solid) {
        ViewName::Solid => View::Solid { coloring },
        ViewName::Wireframe => View::Wireframe {
            background: match arguments.wireframe_over {
                None | Some(LineBackground::Solid) => WireframeBackground::Solid(coloring),
                Some(LineBackground::None) => WireframeBackground::None,
            },
        },
        ViewName::Occlusion => View::Occlusion {
            distance: arguments.occlusion_distance,
        },
        ViewName::Channel(channel) => View::Channel(channel),
    };
    match given_options(arguments).find(|option| !option.is_used_by(view)) {
        Some(option) => Err(Failure::Usage(format!(
            "{} {}",
            option.name(),
            option.need()
        ))),
        None => Ok(view),
    }
}

fn preview_source(kernel: Kernel, imager: ImagerSettings) -> PreviewSource {
    match kernel {
        Kernel::Debug(DebugSettings {
            view: View::Channel(channel),
            ..
        }) => PreviewSource::Channel(channel),
        _ => PreviewSource::Image(imager),
    }
}

fn check_outputs(output: &Path, preview: Option<&Path>) -> Result<(), Failure> {
    check_output_path(output).map_err(Failure::Renderer)?;
    let Some(preview) = preview else {
        return Ok(());
    };
    check_output_path(preview).map_err(Failure::Renderer)?;
    if real_path(output) == real_path(preview) {
        return Err(Failure::Usage(
            "--output and --preview name the same file".to_owned(),
        ));
    }
    Ok(())
}

fn real_path(path: &Path) -> PathBuf {
    let existing = path.canonicalize().ok();
    let new = || {
        let directory = match path.parent()? {
            parent if parent == Path::new("") => Path::new("."),
            parent => parent,
        };
        Some(directory.canonicalize().ok()?.join(path.file_name()?))
    };
    existing.or_else(new).unwrap_or_else(|| path.to_owned())
}

fn find_camera(scene: &Scene, wanted: Option<&str>) -> Result<CameraId, Failure> {
    let mut candidates = scene
        .cameras()
        .filter(|(_, camera)| wanted.is_none_or(|name| *camera.name == *name));
    match (candidates.next(), candidates.next(), wanted) {
        (Some((id, _)), None, _) | (Some((id, _)), Some(_), Some(_)) => Ok(id),
        (None, _, None) => Err(Failure::Usage("the scene has no camera".to_owned())),
        (None, _, Some(name)) => Err(Failure::Usage(format!(
            "the scene has no camera {name:?}{}",
            list_cameras(scene)
        ))),
        (Some(_), Some(_), None) => Err(Failure::Usage(format!(
            "the scene has several cameras, so name one with --camera{}",
            list_cameras(scene)
        ))),
    }
}

fn list_cameras(scene: &Scene) -> String {
    let names = scene
        .cameras()
        .map(|(_, camera)| format!("\n  {:?}", camera.name));
    names.collect::<Vec<_>>().concat()
}

fn open_gpu(adapter: Option<String>) -> Result<GpuContext, Failure> {
    let is_named = adapter.is_some();
    let mut options = GpuOptions::default();
    options.adapter = adapter;
    let context = GpuContext::new(&options).map_err(Failure::Renderer)?;
    check_adapter(context.adapter_name(), context.adapter_kind(), is_named)?;
    Ok(context)
}

fn check_adapter(name: &str, kind: AdapterKind, is_named: bool) -> Result<(), Failure> {
    match kind {
        AdapterKind::Software if !is_named => Err(Failure::SoftwareRenderer(name.to_owned())),
        AdapterKind::Software | AdapterKind::Hardware => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use std::num::NonZeroU32;

    use clap::Parser as _;
    use soma_render::gpu::AdapterKind;
    use soma_render::math::Affine3;
    use soma_render::scene::{Camera, Scene, SceneMetadata, Transform, UpAxis};

    use soma_render::output::{ImagerSettings, PreviewSource};
    use soma_render::render::{
        Channel, ColorMode, Kernel, PassStatus, PathTracingSettings, SamplingSettings,
        SolidColoring, View, WavelengthCount, WireframeBackground,
    };

    use super::{
        RenderArguments, check_adapter, check_outputs, find_camera, follow_passes, kernel,
        parse_distance, parse_exposure, parse_region, parse_resolution, preview_source,
        sampling_settings, view,
    };
    use crate::progress::ProgressOutput;
    use crate::{Arguments, Command, Failure};

    fn scene(cameras: &[&str]) -> Scene {
        let mut scene = Scene::new(SceneMetadata {
            up_axis: UpAxis::Y,
            metres_per_unit: 1.0,
            time_codes_per_second: 24.0,
            time_range: None,
        })
        .unwrap();
        let mut edit = scene.edit();
        for &name in cameras {
            edit.add_camera(Camera {
                name: name.into(),
                transform: Transform::new(Affine3::IDENTITY).unwrap(),
                focal_length: 1.0,
                aperture: [1.0, 1.0],
                aperture_offset: [0.0, 0.0],
                clipping_range: [0.0, 1.0],
                lens: None,
            })
            .unwrap();
        }
        edit.commit().unwrap();
        scene
    }

    fn found(cameras: &[&str], wanted: Option<&str>) -> Result<String, String> {
        let scene = scene(cameras);
        match find_camera(&scene, wanted) {
            Ok(id) => Ok(scene.camera(id).unwrap().name.to_string()),
            Err(Failure::Usage(text)) => Err(text),
            Err(other) => panic!("{other}"),
        }
    }

    #[test]
    fn find_camera_takes_the_only_one_or_the_named_one() {
        assert_eq!(found(&["/A"], None).unwrap(), "/A");
        assert_eq!(found(&["/A", "/B"], Some("/B")).unwrap(), "/B");
    }

    #[test]
    fn find_camera_lists_the_cameras_when_the_choice_is_not_clear() {
        assert_eq!(found(&[], None).unwrap_err(), "the scene has no camera");
        assert_eq!(
            found(&["/A", "/\u{1b}[2J"], None).unwrap_err(),
            "the scene has several cameras, so name one with --camera\n  \"/A\"\n  \"/\\u{1b}[2J\""
        );
        assert_eq!(
            found(&["/A"], Some("/C")).unwrap_err(),
            "the scene has no camera \"/C\"\n  \"/A\""
        );
        let many = found(&["/A"; 12], None).unwrap_err();
        assert_eq!(many.matches("\n  \"/A\"").count(), 12);
    }

    #[test]
    fn check_adapter_refuses_only_software_that_the_user_did_not_name() {
        let (hardware, software) = (AdapterKind::Hardware, AdapterKind::Software);
        for (kind, is_named) in [(hardware, false), (hardware, true), (software, true)] {
            assert!(check_adapter("Example", kind, is_named).is_ok(), "{kind:?}");
        }
        let failure = check_adapter("llvmpipe", software, false).unwrap_err();
        assert!(matches!(failure, Failure::SoftwareRenderer(name) if name == "llvmpipe"));
    }

    fn arguments(more: &[&str]) -> RenderArguments {
        let required = ["soma", "render", "a.usda", "--output", "a.exr"];
        let arguments = Arguments::try_parse_from(required.iter().chain(more)).unwrap();
        let Command::Render(arguments) = arguments.command else {
            panic!("the command is not render");
        };
        *arguments
    }

    #[test]
    fn view_follows_the_arguments() {
        use SolidColoring::{Material, Object, Texture};

        let over = |background| View::Wireframe { background };
        for (more, expected) in [
            (vec![], View::default()),
            (
                vec!["--solid-color", "texture"],
                View::Solid { coloring: Texture },
            ),
            (
                vec!["--view", "wireframe"],
                over(WireframeBackground::Solid(Material)),
            ),
            (
                vec!["--view", "wireframe", "--solid-color", "object"],
                over(WireframeBackground::Solid(Object)),
            ),
            (
                vec!["--view", "wireframe", "--wireframe-over", "none"],
                over(WireframeBackground::None),
            ),
            (
                vec!["--view", "occlusion"],
                View::Occlusion { distance: None },
            ),
            (
                vec!["--view", "occlusion", "--occlusion-distance", "0.5"],
                View::Occlusion {
                    distance: Some(0.5),
                },
            ),
            (
                vec!["--view", "base-color"],
                View::Channel(Channel::BaseColor),
            ),
        ] {
            assert_eq!(view(&arguments(&more)).unwrap(), expected, "{more:?}");
        }
    }

    #[test]
    fn kernel_rejects_every_option_that_it_would_ignore() {
        for more in [
            ["--solid-color", "object", "--view", "occlusion"].as_slice(),
            &["--solid-color", "object", "--view", "depth"],
            &[
                "--solid-color",
                "object",
                "--view",
                "wireframe",
                "--wireframe-over",
                "none",
            ],
            &["--wireframe-over", "none"],
            &["--occlusion-distance", "1", "--view", "wireframe"],
            &["--samples", "64", "--view", "depth"],
            &["--seed", "0", "--view", "depth"],
            &["--exposure", "0", "--preview", "a.png", "--view", "depth"],
            &["--color", "rgb"],
            &["--wavelengths", "4", "--view", "depth"],
            &["--max-depth", "8", "--view", "occlusion"],
        ] {
            let more = [more, &["--kernel", "debug"]].concat();
            let Err(Failure::Usage(problem)) = kernel(&arguments(&more)) else {
                panic!("{more:?} is accepted");
            };
            assert!(problem.starts_with(more[0]), "{problem}");
        }
        for more in [
            ["--samples", "2", "--seed", "3"].as_slice(),
            &["--samples", "2", "--seed", "3", "--view", "occlusion"],
            &["--exposure", "-1.5", "--preview", "a.png"],
        ] {
            let more = [more, &["--kernel", "debug"]].concat();
            assert!(kernel(&arguments(&more)).is_ok(), "{more:?}");
        }
    }

    #[test]
    fn kernel_follows_the_arguments() {
        let settings = |color, max_depth| {
            let mut settings = PathTracingSettings::default();
            settings.color = color;
            settings.max_depth = max_depth;
            Kernel::PathTracing(settings)
        };
        let spectral = |count| ColorMode::Spectral {
            wavelengths: WavelengthCount::new(count).unwrap(),
        };
        for (more, expected) in [
            ([].as_slice(), settings(spectral(4), 8)),
            (&["--kernel", "path"], PathTracingSettings::default().into()),
            (&["--color", "rgb"], settings(ColorMode::Rgb, 8)),
            (
                &[
                    "--wavelengths",
                    "7",
                    "--max-depth",
                    "0",
                    "--aov",
                    "variance",
                ],
                settings(spectral(7), 0),
            ),
            (&["--kernel", "debug"], View::default().into()),
            (
                &["--kernel", "debug", "--view", "uv", "--aov", "depth"],
                View::Channel(Channel::Uv).into(),
            ),
        ] {
            assert_eq!(kernel(&arguments(more)).unwrap(), expected, "{more:?}");
        }
    }

    #[test]
    fn kernel_rejects_the_options_of_the_other_kernel() {
        for more in [
            ["--view", "solid"].as_slice(),
            &["--view", "depth", "--kernel", "path"],
            &["--solid-color", "object"],
            &["--wireframe-over", "none"],
            &["--occlusion-distance", "1"],
        ] {
            let Err(Failure::Usage(problem)) = kernel(&arguments(more)) else {
                panic!("{more:?} is accepted");
            };
            assert!(problem.starts_with(more[0]), "{problem}");
            assert!(problem.contains("add `--kernel debug`"), "{problem}");
        }
        for more in [
            ["--max-depth", "8"].as_slice(),
            &["--color", "spectral"],
            &["--wavelengths", "4"],
            &["--aov", "depth,variance"],
        ] {
            let given = [more, &["--kernel", "debug"]].concat();
            let Err(Failure::Usage(problem)) = kernel(&arguments(&given)) else {
                panic!("{more:?} is accepted");
            };
            assert!(problem.starts_with(more[0]), "{problem}");
            assert!(problem.contains("leave out `--kernel debug`"), "{problem}");
        }
        let failure = kernel(&arguments(&["--color", "rgb", "--wavelengths", "4"])).unwrap_err();
        assert!(matches!(failure, Failure::Usage(_)), "{failure}");
        let failure = kernel(&arguments(&["--max-depth", "1025"])).unwrap_err();
        assert_eq!(failure.exit_status(), 2, "{failure}");
    }

    #[test]
    fn sampling_settings_follow_the_arguments() {
        let sampling = sampling_settings(&arguments(&[]));
        assert_eq!(sampling, SamplingSettings::default());
        let sampling = sampling_settings(&arguments(&["--samples", "7", "--seed", "4294967295"]));
        assert_eq!((sampling.samples.get(), sampling.seed), (7, u32::MAX));
    }

    #[test]
    fn preview_source_is_the_image_or_the_channel_of_the_view() {
        let mut imager = ImagerSettings::default();
        imager.exposure = -1.5;
        assert_eq!(
            preview_source(View::default().into(), imager),
            PreviewSource::Image(imager)
        );
        assert_eq!(
            preview_source(PathTracingSettings::default().into(), imager),
            PreviewSource::Image(imager)
        );
        assert_eq!(
            preview_source(View::Channel(Channel::Uv).into(), imager),
            PreviewSource::Channel(Channel::Uv)
        );
    }

    #[test]
    fn parse_distance_and_parse_exposure_reject_what_they_cannot_use() {
        assert!(parse_distance("0.25").is_ok() && parse_exposure("-2").is_ok());
        for text in ["", "far", "NaN", "inf", "1e99"] {
            assert!(parse_distance(text).is_err(), "{text}");
            assert!(parse_exposure(text).is_err(), "{text}");
        }
        assert!(parse_distance("0").is_err() && parse_distance("-1").is_err());
    }

    #[test]
    fn parse_resolution_accepts_two_positive_numbers_only() {
        let sides = parse_resolution("640x480").unwrap().map(NonZeroU32::get);
        assert_eq!(sides, [640, 480]);
        for text in [
            "",
            "640",
            "640x",
            "x480",
            "0x480",
            "640x-1",
            "640x480x3",
            "4294967296x1",
        ] {
            assert!(parse_resolution(text).is_err(), "{text}");
        }
    }

    #[test]
    fn parse_region_accepts_an_offset_and_a_positive_size_only() {
        let region = parse_region("0,5,640,480").unwrap();
        assert_eq!(region.offset, [0, 5]);
        assert_eq!(region.size.map(NonZeroU32::get), [640, 480]);
        for text in [
            "",
            "1,2,3",
            "1,2,3,4,5",
            "1,2,0,4",
            "1,2,3,0",
            "-1,2,3,4",
            "1,2,3,",
            "1,2,3,4294967296",
        ] {
            assert!(parse_region(text).is_err(), "{text}");
        }
    }

    #[test]
    fn check_outputs_rejects_two_names_of_one_file() {
        let directory = tempfile::tempdir().unwrap();
        let image = directory.path().join("image");
        let again = directory.path().join(".").join("image");
        let other = directory.path().join("other");
        for _ in ["missing", "present"] {
            assert!(check_outputs(&image, None).is_ok());
            assert!(check_outputs(&image, Some(&other)).is_ok());
            let failure = check_outputs(&image, Some(&again)).unwrap_err();
            assert!(matches!(failure, Failure::Usage(_)), "{failure}");
            std::fs::write(&image, "old").unwrap();
        }
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink("image", &other).unwrap();
            let failure = check_outputs(&image, Some(&other)).unwrap_err();
            assert!(matches!(failure, Failure::Usage(_)), "{failure}");
        }
    }

    #[test]
    fn follow_passes_ends_the_line_of_a_terminal_after_a_failure() {
        for last in [Ok(PassStatus::Cancelled), Err("it failed")] {
            let mut bytes = Vec::new();
            let mut results = [Ok(PassStatus::Added { samples: 1 }), last].into_iter();
            let progress = ProgressOutput::new(&mut bytes, true, 3);
            let complete = follow_passes(progress, || results.next().unwrap());
            assert_eq!(complete, last.map(|_| 1));
            let text = String::from_utf8(bytes).unwrap();
            assert!(
                text.ends_with("1 of 3 samples, 0 s, about 0 s left\n"),
                "{text:?}"
            );
        }
    }

    mod gpu {
        use std::process::ExitCode;

        use clap::Parser as _;
        use soma_render::gpu::{GpuContext, GpuOptions};

        use super::super::render;
        use crate::interrupt::{INTERRUPTED, Interrupts};
        use crate::{Arguments, Command};

        #[test]
        fn gpu_render_writes_no_image_when_it_is_interrupted_before_the_first_pass() {
            let context = GpuContext::new(&GpuOptions::default()).unwrap();
            let directory = tempfile::tempdir().unwrap();
            let scene = directory.path().join("scene.usda");
            let output = directory.path().join("image.exr");
            std::fs::write(&scene, "#usda 1.0\ndef Camera \"Camera\"\n{\n}\n").unwrap();
            let given = [
                "soma",
                "render",
                scene.to_str().unwrap(),
                "--output",
                output.to_str().unwrap(),
                "--adapter",
                context.adapter_name(),
            ];
            let Command::Render(arguments) = Arguments::parse_from(given).command else {
                panic!("the command is not render");
            };

            let interrupts = Interrupts::default();
            interrupts.token().cancel();
            let status = render(*arguments, &interrupts).unwrap();
            assert_eq!(status, ExitCode::from(INTERRUPTED));
            assert!(!output.exists());
        }
    }
}
