use std::fs;
use std::io;
use std::num::NonZeroU32;
use std::path::{Path, PathBuf};

use openusd::ar::CacheScope;
use openusd::sdf::FormatError;
use openusd::usd::{Stage, TimeCode};
use openusd::usda::ParseError;
use openusd_schemas::geom;
use soma_render::scene::{Scene, SceneMetadata, SceneTime, UpAxis};

use crate::diagnostic::{
    Diagnostic, DiagnosticKind, Diagnostics, DroppedDiagnostics, TextPosition,
};
use crate::error::{Error, ErrorKind, Result};
use crate::limits::Limits;
use crate::resolver::Assets;
use crate::text::{first_line, first_lines};
use crate::time::ReadTime;
use crate::walk::Reader;

/// The settings of [`read_scene`].
///
/// Start from [`ReadOptions::default`] and change the fields that differ.
///
/// # Examples
///
/// ```
/// use soma_render_usd::{ReadOptions, Strictness};
///
/// let mut options = ReadOptions::default();
/// options.strictness = Strictness::Lenient;
/// options.asset_roots.push("/tmp/assets".into());
/// ```
#[derive(Clone, Debug, Default, PartialEq)]
#[non_exhaustive]
pub struct ReadOptions {
    /// The time at which animated values are read. The default is the time
    /// that USD uses for values without animation. A value that exists only at
    /// other times then gives a [`Diagnostic`].
    pub time: SceneTime,
    /// What happens when content of the scene is broken. The default is
    /// [`Strictness::Strict`].
    pub strictness: Strictness,
    /// The directories, next to the directory of the root file, below which the
    /// reader can open files. It opens no other file, whatever the scene names.
    /// The default is empty.
    pub asset_roots: Vec<PathBuf>,
    /// The largest amounts that the read may use.
    pub limits: Limits,
}

/// What [`read_scene`] does when content of the scene is broken.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[expect(
    clippy::exhaustive_enums,
    reason = "a read either accepts broken content or does not"
)]
pub enum Strictness {
    /// Fails after the whole scene was read, with all the problems.
    #[default]
    Strict,
    /// Leaves out the broken content and returns the rest of the scene.
    Lenient,
}

/// The scene that [`read_scene`] returns, with the problems it found.
#[derive(Debug)]
#[non_exhaustive]
pub struct ReadOutcome {
    /// The scene.
    pub scene: Scene,
    /// The problems of the scene. After a strict read, these are only warnings.
    pub diagnostics: Vec<Diagnostic>,
    /// The number of problems that are missing from
    /// [`ReadOutcome::diagnostics`], or [`None`]
    /// when it holds all of them.
    pub dropped: Option<DroppedDiagnostics>,
}

/// Reads a USD file and the files that it names into a scene.
///
/// Use this for `.usda`, `.usdc`, `.usd`, and `.usdz` files. The reader opens
/// files only below the directory of the root file and below
/// [`ReadOptions::asset_roots`]. It starts no thread, and the scene can move to
/// another thread.
///
/// # Examples
///
/// ```
/// use soma_render_usd::{ReadOptions, read_scene};
///
/// let directory = tempfile::tempdir()?;
/// let path = directory.path().join("triangle.usda");
/// std::fs::write(
///     &path,
///     r#"#usda 1.0
/// def Mesh "Triangle" {
///     uniform token subdivisionScheme = "none"
///     int[] faceVertexCounts = [3]
///     int[] faceVertexIndices = [0, 1, 2]
///     point3f[] points = [(0, 0, 0), (1, 0, 0), (0, 1, 0)]
/// }
/// "#,
/// )?;
///
/// let outcome = read_scene(&path, &ReadOptions::default())?;
/// assert_eq!(outcome.scene.instances().len(), 1);
/// assert!(outcome.diagnostics.is_empty());
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
///
/// # Errors
///
/// Returns an error of one of these kinds:
///
/// - [`ErrorKind::Io`] when the root file cannot be read.
/// - [`ErrorKind::InvalidPath`] when its path is not valid UTF-8.
/// - [`ErrorKind::Syntax`] when it is malformed.
/// - [`ErrorKind::UnsupportedFormat`] when it is not a USD file.
/// - [`ErrorKind::InvalidOptions`] when an asset root cannot be opened or is
///   not a directory.
/// - [`ErrorKind::LimitExceeded`] when the scene exceeds one of the
///   [`Limits`].
/// - [`ErrorKind::InvalidScene`] when the read is strict and found a problem
///   with the severity [`Severity::Error`](crate::Severity::Error).
pub fn read_scene(path: impl AsRef<Path>, options: &ReadOptions) -> Result<ReadOutcome> {
    read_root(path.as_ref(), options)
}

fn read_root(path: &Path, options: &ReadOptions) -> Result<ReadOutcome> {
    let root = root_file(path)?;
    let assets = Assets::new(asset_roots(path, &root, options)?, &options.limits);
    let _packages = CacheScope::begin();
    let stage = Stage::builder()
        .schema_registry(openusd_schemas::schema_registry())
        .resolver(assets.clone())
        .open(&root)
        .map_err(|error| match assets.check_limits() {
            Err(exceeded) => Error::new(ErrorKind::LimitExceeded, path, exceeded.describe()),
            Ok(()) => open_error(path, &root, &error, options),
        })?;

    let mut diagnostics = Diagnostics::new(options.limits.max_diagnostics);
    let metadata = read_metadata(&stage, &root, &mut diagnostics);
    let up_axis = metadata.up_axis;
    let internal = |error: soma_render::Error| {
        Error::new(ErrorKind::InvalidScene, path, "the scene was not accepted")
            .with_source(error.to_string())
    };
    let mut scene = Scene::new(metadata).map_err(internal)?;
    let time = ReadTime::new(match options.time {
        SceneTime::Default => None,
        SceneTime::At(time) => Some(TimeCode::new(time.value())),
    });
    let mut reader = Reader::new(
        stage,
        time,
        assets,
        &options.limits,
        diagnostics,
        scene.edit(),
        up_axis,
    );
    let walked = reader.read_world();
    reader.report_unconverted_images();
    reader.report_replaced_models();
    reader.report_composition();
    let walked = walked.and_then(|()| reader.assets.check_limits());
    let Reader {
        diagnostics, edit, ..
    } = reader;
    if let Err(exceeded) = walked {
        return Err(
            Error::new(ErrorKind::LimitExceeded, path, exceeded.describe())
                .with_diagnostics(diagnostics),
        );
    }
    if let (Strictness::Strict, Some(first)) = (options.strictness, diagnostics.first_error()) {
        let problem = match diagnostics.error_count() {
            1 => format!("the scene has an error: {}", first.summary()),
            count => format!(
                "the scene has {count} errors, and the first is: {}",
                first.summary()
            ),
        };
        return Err(
            Error::new(ErrorKind::InvalidScene, path, problem).with_diagnostics(diagnostics)
        );
    }
    edit.commit().map_err(internal)?;
    let (diagnostics, dropped) = diagnostics.into_parts();
    Ok(ReadOutcome {
        scene,
        diagnostics,
        dropped,
    })
}

fn root_file(path: &Path) -> Result<String> {
    let invalid_path = || Error::new(ErrorKind::InvalidPath, path, "the path is not valid UTF-8");
    let io_error = |error: io::Error| {
        Error::new(ErrorKind::Io, path, "the file cannot be read").with_source(error.to_string())
    };
    if path.to_str().is_none() {
        return Err(invalid_path());
    }
    let file = path.canonicalize().map_err(io_error)?;
    if !fs::metadata(&file).map_err(io_error)?.is_file() {
        return Err(Error::new(
            ErrorKind::Io,
            path,
            "the path does not lead to a regular file",
        ));
    }
    fs::File::open(&file).map_err(io_error)?;
    file.into_os_string()
        .into_string()
        .map_err(|_path| invalid_path())
}

fn asset_roots(path: &Path, root: &str, options: &ReadOptions) -> Result<Vec<PathBuf>> {
    let mut roots: Vec<PathBuf> = Path::new(root)
        .parent()
        .map(Path::to_owned)
        .into_iter()
        .collect();
    for directory in &options.asset_roots {
        let invalid = |problem: &str| {
            let problem = format!("the asset root {} {problem}", directory.display());
            Error::new(ErrorKind::InvalidOptions, path, problem)
        };
        let resolved = directory
            .canonicalize()
            .map_err(|error| invalid("cannot be opened").with_source(error.to_string()))?;
        if !resolved.is_dir() {
            return Err(invalid("is not a directory"));
        }
        roots.push(resolved);
    }
    Ok(roots)
}

fn open_error(path: &Path, root: &str, error: &openusd::Error, options: &ReadOptions) -> Error {
    let (kind, problem) = match error {
        openusd::Error::Io(source) | openusd::Error::Format(FormatError::Io(source))
            if !is_damage(source) =>
        {
            (ErrorKind::Io, "the file cannot be read")
        }
        openusd::Error::UnresolvedAsset(_) => (ErrorKind::Io, "the file cannot be read"),
        openusd::Error::UnsupportedFormat(_)
        | openusd::Error::Format(FormatError::Unrecognized { .. }) => {
            (ErrorKind::UnsupportedFormat, "the file is not a USD file")
        }
        _ => (ErrorKind::Syntax, "the file is malformed"),
    };
    let text = first_lines(&error.to_string());
    let mut diagnostics = Diagnostics::new(options.limits.max_diagnostics);
    if let Some(syntax) = syntax_error(error) {
        diagnostics.push(
            Diagnostic::new(
                DiagnosticKind::MalformedLayer,
                first_line(&syntax.to_string()),
            )
            .in_file(root)
            .at_position(position(syntax)),
        );
    }
    Error::new(kind, path, problem)
        .with_source(text)
        .with_diagnostics(diagnostics)
}

fn is_damage(error: &io::Error) -> bool {
    matches!(
        error.kind(),
        io::ErrorKind::UnexpectedEof | io::ErrorKind::InvalidData | io::ErrorKind::InvalidInput
    )
}

fn syntax_error(error: &openusd::Error) -> Option<&ParseError> {
    match error {
        openusd::Error::Parse(error) => Some(error),
        openusd::Error::Format(FormatError::Decode(error)) => error.downcast_ref(),
        _ => None,
    }
}

fn position(error: &ParseError) -> Option<TextPosition> {
    let number = |number| u32::try_from(number).ok().and_then(NonZeroU32::new);
    Some(TextPosition {
        line: number(error.line())?,
        column: number(error.column())?,
    })
}

fn read_metadata(stage: &Stage, root: &str, diagnostics: &mut Diagnostics) -> SceneMetadata {
    const DEFAULT_METRES_PER_UNIT: f64 = 0.01;
    const DEFAULT_TIME_CODES_PER_SECOND: f64 = 24.0;
    let mut invalid = |message: String| {
        diagnostics.push(Diagnostic::new(DiagnosticKind::InvalidData, message).in_file(root));
    };
    let up_axis = match geom::stage_up_axis(stage) {
        Ok(geom::UpAxis::Y) => UpAxis::Y,
        Ok(geom::UpAxis::Z) => UpAxis::Z,
        Err(error) => {
            invalid(invalid_metadata("upAxis", &error));
            UpAxis::Y
        }
    };
    let metres_per_unit = geom::stage_meters_per_unit(stage)
        .map_err(|error| invalid_metadata("metersPerUnit", &error))
        .and_then(|number| above_zero("metersPerUnit", number))
        .unwrap_or_else(|message| {
            invalid(message);
            DEFAULT_METRES_PER_UNIT
        });
    let is_authored = stage.has_authored_stage_metadata("timeCodesPerSecond");
    let name = if is_authored.unwrap_or(true) {
        "timeCodesPerSecond"
    } else {
        "framesPerSecond"
    };
    let time_codes_per_second = check_number(stage, name)
        .and_then(|()| above_zero(name, stage.time_codes_per_second()))
        .unwrap_or_else(|message| {
            invalid(message);
            DEFAULT_TIME_CODES_PER_SECOND
        });
    let time_range = time_range(stage).unwrap_or_else(|message| {
        invalid(message);
        None
    });
    SceneMetadata {
        up_axis,
        metres_per_unit,
        time_codes_per_second,
        time_range,
    }
}

fn time_range(stage: &Stage) -> std::result::Result<Option<[f64; 2]>, String> {
    check_number(stage, "startTimeCode")?;
    check_number(stage, "endTimeCode")?;
    if !stage.has_authored_time_code_range() {
        return Ok(None);
    }
    let [start, end] = [stage.start_time_code(), stage.end_time_code()];
    if start.is_finite() && end.is_finite() && start <= end {
        return Ok(Some([start, end]));
    }
    Err(format!(
        "the time codes from {start} to {end} are not a range of finite numbers"
    ))
}

fn above_zero(name: &str, number: f64) -> std::result::Result<f64, String> {
    if number.is_finite() && number > 0.0 {
        return Ok(number);
    }
    Err(format!(
        "{name} is {number}, which is not a finite number above zero"
    ))
}

fn check_number(stage: &Stage, name: &str) -> std::result::Result<(), String> {
    let value = stage
        .stage_metadata(name)
        .map_err(|error| invalid_metadata(name, &error))?;
    if value.is_none_or(|value| f64::try_from(value).is_ok()) {
        return Ok(());
    }
    Err(format!("{name} holds a value of the wrong type"))
}

fn invalid_metadata(name: &str, error: &impl ToString) -> String {
    format!("{name} is invalid: {}", first_lines(&error.to_string()))
}
