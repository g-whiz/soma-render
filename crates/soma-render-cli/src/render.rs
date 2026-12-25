use std::io::{self, Write};
use std::num::NonZeroU32;
use std::path::PathBuf;

use clap::Args;
use clap::builder::{PossibleValuesParser, TypedValueParser as _};
use soma_render::gpu::{AdapterKind, GpuContext, GpuOptions};
use soma_render::output::write_exr;
use soma_render::render::{Channel, PassStatus, Render, RenderTarget};
use soma_render::scene::{CameraId, Scene, SceneTime, TimeCode};
use soma_render_usd::{Diagnostic, DroppedDiagnostics, ReadOptions, Strictness, read_scene};

use crate::Failure;

#[derive(Args)]
pub(crate) struct RenderArguments {
    /// The USD file with the scene
    scene: PathBuf,
    /// The EXR file to write, which replaces an existing file
    #[arg(long, value_name = "FILE")]
    output: PathBuf,
    /// The channels to write, separated by commas
    #[arg(
        long,
        value_name = "NAMES",
        required = true,
        value_delimiter = ',',
        value_parser = channel_parser()
    )]
    aov: Vec<Channel>,
    /// The prim path of the camera, which is needed when the scene has several
    #[arg(long, value_name = "NAME")]
    camera: Option<String>,
    /// The width and the height of the image in pixels
    #[arg(long, value_name = "WxH", default_value = "1280x720", value_parser = parse_resolution)]
    resolution: [NonZeroU32; 2],
    /// The time code at which animated values are read [default: the values without animation]
    #[arg(long, value_name = "CODE", allow_negative_numbers = true, value_parser = parse_time)]
    time: Option<TimeCode>,
    /// Leave out broken content of the scene instead of failing
    #[arg(long)]
    lenient: bool,
    /// Another directory from which the scene can open files, which can be repeated
    #[arg(long, value_name = "DIR")]
    asset_root: Vec<PathBuf>,
    /// A part of the name of the GPU to use, as `soma devices` prints it
    #[arg(long, value_name = "TEXT")]
    adapter: Option<String>,
}

fn channel_parser() -> impl clap::builder::TypedValueParser<Value = Channel> {
    let names = Channel::ALL.iter().map(|channel| channel.name());
    PossibleValuesParser::new(names).try_map(|name| {
        let mut channels = Channel::ALL.iter().copied();
        channels
            .find(|channel| channel.name() == name)
            .ok_or("no channel has this name")
    })
}

fn parse_resolution(text: &str) -> Result<[NonZeroU32; 2], &'static str> {
    let side = |side: &str| side.parse::<NonZeroU32>().ok();
    text.split_once('x')
        .and_then(|(width, height)| Some([side(width)?, side(height)?]))
        .ok_or("it is not two whole numbers above zero, such as 1280x720")
}

fn parse_time(text: &str) -> Result<TimeCode, String> {
    let value = text
        .parse()
        .map_err(|error: std::num::ParseFloatError| error.to_string())?;
    TimeCode::new(value).map_err(|error| error.to_string())
}

pub(crate) fn render(arguments: RenderArguments) -> Result<(), Failure> {
    let mut options = ReadOptions::default();
    options.time = arguments.time.map_or(SceneTime::Default, SceneTime::At);
    options.asset_roots = arguments.asset_root;
    if arguments.lenient {
        options.strictness = Strictness::Lenient;
    }
    let outcome = read_scene(&arguments.scene, &options).map_err(Failure::Scene)?;
    #[expect(
        let_underscore_drop,
        clippy::let_underscore_must_use,
        reason = "a failed write to standard error has no other stream to be reported on, and the image does not depend on it"
    )]
    let _ = write_diagnostics(
        &mut io::stderr().lock(),
        &outcome.diagnostics,
        outcome.dropped,
    );

    let mut target = RenderTarget::new(find_camera(&outcome.scene, arguments.camera.as_deref())?);
    target.film.resolution = arguments.resolution;
    target.aovs = arguments.aov;

    let context = open_gpu(arguments.adapter)?;
    let mut render = Render::new(&context, &outcome.scene, &target).map_err(Failure::Renderer)?;
    while render.render_pass().map_err(Failure::Renderer)? != PassStatus::Finished {}
    let image = render.read_image().map_err(Failure::Renderer)?;
    write_exr(&arguments.output, &image).map_err(Failure::Renderer)
}

pub(crate) fn write_diagnostics(
    output: &mut impl Write,
    diagnostics: &[Diagnostic],
    dropped: Option<DroppedDiagnostics>,
) -> io::Result<()> {
    for diagnostic in diagnostics {
        writeln!(output, "{diagnostic}")?;
    }
    if let Some(dropped) = dropped {
        writeln!(
            output,
            "{}: {} more problems of the scene are not shown",
            dropped.highest_severity, dropped.count
        )?;
    }
    Ok(())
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
    const SHOWN: usize = 10;

    let cameras = scene.cameras();
    let hidden = cameras.len().saturating_sub(SHOWN);
    let mut lines = vec![String::new()];
    lines.extend(
        cameras
            .take(SHOWN)
            .map(|(_, camera)| format!("  {:?}", camera.name)),
    );
    if hidden > 0 {
        lines.push(format!("  and {hidden} more"));
    }
    lines.join("\n")
}

fn open_gpu(adapter: Option<String>) -> Result<GpuContext, Failure> {
    let is_named = adapter.is_some();
    let mut options = GpuOptions::default();
    options.adapter = adapter;
    let context = GpuContext::new(&options).map_err(Failure::Renderer)?;
    match context.adapter_kind() {
        AdapterKind::Software if !is_named => {
            Err(Failure::SoftwareRenderer(context.adapter_name().to_owned()))
        }
        AdapterKind::Software | AdapterKind::Hardware => Ok(context),
    }
}

#[cfg(test)]
mod tests {
    use soma_render::math::Affine3;
    use soma_render::scene::{Camera, Scene, SceneMetadata, Transform, UpAxis};

    use std::num::NonZeroU32;

    use super::{find_camera, parse_resolution, parse_time};
    use crate::Failure;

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
        let many = ["/A"; 12];
        assert!(found(&many, None).unwrap_err().ends_with("\n  and 2 more"));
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
    fn parse_time_rejects_what_is_not_finite() {
        assert_eq!(
            parse_time("-1.5").unwrap().value().to_bits(),
            (-1.5_f64).to_bits()
        );
        for text in ["", "noon", "NaN", "inf"] {
            assert!(parse_time(text).is_err(), "{text}");
        }
    }
}
