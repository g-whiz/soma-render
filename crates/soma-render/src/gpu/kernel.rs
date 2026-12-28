use std::error::Error as StdError;
use std::path::Path;

use slang_compiler::GlobalSession;
use slango::Module;
use tempfile::TempDir;

use super::GpuContext;
use crate::node::{
    LINK_TIME_COLOR, LINK_TIME_TYPE, NodeFile, UNIMPORTABLE, importable_path, invalid,
};
use crate::render::{ColorMode, shader_constants};
use crate::temporary::Listing;
use crate::{Error, ErrorKind, Result};

mod check;

use check::Sources;
pub(crate) use check::check;

const WRITE: &str = "write the shaders to a temporary directory";
const LOAD: &str = "load a shader";

const PACKAGE: &str = "soma";
const WRAPPER: &str = "soma_wrapper.slang";

const AMBIGUOUS: &str = "ambiguous";
const CLASH: &str = ", because the file or one that it imports has a type or a function with the name of one in the renderer, so rename it";
const MAX_LINE_BYTES: usize = 1024;
const PLACE: &str = "--> ";
const STARTS: [&str; 3] = ["error", "fatal error", "warning"];

const CONSTANTS: &str = "constants.slang";

const SOURCES: &[(&str, &str)] = &[
    (
        "albedo.slang",
        include_str!("../../slang/soma/albedo.slang"),
    ),
    ("bsdf.slang", include_str!("../../slang/soma/bsdf.slang")),
    (
        "camera.slang",
        include_str!("../../slang/soma/camera.slang"),
    ),
    (
        "channel.slang",
        include_str!("../../slang/soma/channel.slang"),
    ),
    ("color.slang", include_str!("../../slang/soma/color.slang")),
    (
        "color_matching.slang",
        include_str!("../../slang/soma/color_matching.slang"),
    ),
    ("debug.slang", include_str!("../../slang/soma/debug.slang")),
    (
        "direction.slang",
        include_str!("../../slang/soma/direction.slang"),
    ),
    ("film.slang", include_str!("../../slang/soma/film.slang")),
    ("glass.slang", include_str!("../../slang/soma/glass.slang")),
    ("light.slang", include_str!("../../slang/soma/light.slang")),
    (
        "material.slang",
        include_str!("../../slang/soma/material.slang"),
    ),
    (
        "medium.slang",
        include_str!("../../slang/soma/medium.slang"),
    ),
    (
        "microfacet.slang",
        include_str!("../../slang/soma/microfacet.slang"),
    ),
    (
        "offset.slang",
        include_str!("../../slang/soma/offset.slang"),
    ),
    (
        "open_pbr.slang",
        include_str!("../../slang/soma/open_pbr.slang"),
    ),
    ("path.slang", include_str!("../../slang/soma/path.slang")),
    (
        "random.slang",
        include_str!("../../slang/soma/random.slang"),
    ),
    ("scene.slang", include_str!("../../slang/soma/scene.slang")),
    (
        "spectrum.slang",
        include_str!("../../slang/soma/spectrum.slang"),
    ),
    (
        "texture.slang",
        include_str!("../../slang/soma/texture.slang"),
    ),
    #[cfg(test)]
    (
        "texture_check.slang",
        include_str!("../../slang/soma/texture_check.slang"),
    ),
    (
        "tracer.slang",
        include_str!("../../slang/soma/tracer.slang"),
    ),
    ("view.slang", include_str!("../../slang/soma/view.slang")),
];

#[derive(Debug)]
pub(crate) struct ShaderFiles {
    directory: TempDir,
    _listing: Listing,
}

impl ShaderFiles {
    pub(crate) fn new() -> Result<Self> {
        Self::new_in(&std::env::temp_dir())
    }

    fn new_in(parent: &Path) -> Result<Self> {
        let shown = parent.to_string_lossy();
        let failed = |error: std::io::Error| {
            let detail = format!("the directory {shown:?} does not take them");
            Error::new(ErrorKind::TemporaryFiles, WRITE, detail).caused_by(&error)
        };
        let parent = std::path::absolute(parent).map_err(failed)?;
        if importable_path(&parent).is_none() {
            return Err(Error::new(
                ErrorKind::TemporaryFiles,
                WRITE,
                format!("the path {shown:?} {UNIMPORTABLE}"),
            ));
        }
        let create = || {
            let directory = private_directory(&parent)?;
            write_sources(&directory.path().join(PACKAGE))?;
            Ok(directory)
        };
        let (directory, listing) = Listing::create(create, TempDir::path).map_err(failed)?;
        Ok(Self {
            directory,
            _listing: listing,
        })
    }

    pub(crate) fn directory(&self) -> &Path {
        self.directory.path()
    }
}

fn write_sources(package: &Path) -> std::io::Result<()> {
    std::fs::create_dir(package)?;
    for &(name, text) in SOURCES {
        std::fs::write(package.join(name), text)?;
    }
    std::fs::write(package.join(CONSTANTS), shader_constants())
}

fn private_directory(parent: &Path) -> std::io::Result<TempDir> {
    let mut builder = tempfile::Builder::new();
    builder.prefix("soma-render-");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        builder.permissions(std::fs::Permissions::from_mode(0o700));
    }
    builder.tempdir_in(parent)
}

pub(crate) struct KernelSource {
    pub(crate) file: &'static str,
    pub(crate) body: &'static str,
    pub(crate) color: Option<ColorMode>,
}

pub(super) struct Loaded {
    sources: Sources,
    module: Module,
}

impl GpuContext {
    pub(crate) fn load_kernel(
        &self,
        kernel: &KernelSource,
        texture: Option<&NodeFile>,
    ) -> Result<Module> {
        let Some(node) = texture else {
            let source = wrapper(self.files.directory(), kernel, None);
            if let Some(module) = self.kept(&source, &Sources::default()) {
                return Ok(module);
            }
            let module = self.compile(kernel, None, &source)?;
            self.keep(source, Sources::default(), &module);
            return Ok(module);
        };
        let global = check::global_session()?;
        let sources = check::list_sources(&global, &self.files, kernel, node)?;
        let source = wrapper(self.files.directory(), kernel, texture);
        if let Some(sources) = &sources
            && let Some(module) = self.kept(&source, sources)
        {
            return Ok(module);
        }
        let session = check::session(&global, &self.files)?;
        check::check_node(&session, &self.files, std::slice::from_ref(kernel), node)?;
        self.load_checked(&global, kernel, node, sources)
    }

    fn load_checked(
        &self,
        global: &GlobalSession,
        kernel: &KernelSource,
        node: &NodeFile,
        sources: Option<Sources>,
    ) -> Result<Module> {
        let source = wrapper(self.files.directory(), kernel, Some(node));
        let module = self.compile(kernel, Some(node), &source)?;
        let after = check::list_sources(global, &self.files, kernel, node)?;
        match sources {
            Some(sources) if after.as_ref() == Some(&sources) => {
                self.keep(source, sources, &module);
                Ok(module)
            }
            Some(_) | None => Err(invalid(
                "the file, or a file that it imports, changed while the renderer loaded it",
            )),
        }
    }

    fn compile(
        &self,
        kernel: &KernelSource,
        texture: Option<&NodeFile>,
        source: &str,
    ) -> Result<Module> {
        self.device
            .load_module_from_source("soma_wrapper", source)
            .map_err(|error| load_error(&self.files, kernel, texture, &error))
    }

    fn kept(&self, source: &str, sources: &Sources) -> Option<Module> {
        let kernels = self.kernels.borrow();
        let loaded = kernels.get(source).filter(|it| it.sources == *sources)?;
        Some(loaded.module.clone())
    }

    fn keep(&self, source: String, sources: Sources, module: &Module) {
        let module = module.clone();
        let loaded = Loaded { sources, module };
        self.kernels.borrow_mut().insert(source, loaded);
    }
}

fn wrapper(directory: &Path, kernel: &KernelSource, texture: Option<&NodeFile>) -> String {
    let kernel_file = directory.join(PACKAGE).join(kernel.file);
    let color = kernel
        .color
        .map_or_else(String::new, |color| color_choice(directory, color));
    let texture = texture.map_or_else(String::new, |node| texture_choice(directory, node));
    format!(
        "import \"{}\";\n{color}{texture}{}",
        kernel_file.display(),
        kernel.body
    )
}

fn color_choice(directory: &Path, color: ColorMode) -> String {
    let interface_file = directory.join(PACKAGE).join("color.slang");
    format!(
        "import \"{}\";\nexport struct {LINK_TIME_COLOR} : IColor = {};\n",
        interface_file.display(),
        color.shader_type()
    )
}

fn texture_choice(directory: &Path, node: &NodeFile) -> String {
    format!(
        "{}import \"{}\";\nexport struct {LINK_TIME_TYPE} : ITexture = {};\n",
        texture_import(directory),
        node.path(),
        node.type_name()
    )
}

fn texture_import(directory: &Path) -> String {
    let interface_file = directory.join(PACKAGE).join("texture.slang");
    format!("import \"{}\";\n", interface_file.display())
}

fn load_error(
    files: &ShaderFiles,
    kernel: &KernelSource,
    texture: Option<&NodeFile>,
    error: &slango::Error,
) -> Error {
    let log = error.diagnostics().as_str();
    load_failure(error.kind(), origin(log, error.source()), kernel.file).map_or_else(
        || shader_failure(files, kernel, texture, log, error),
        |failure| failure.caused_by(error),
    )
}

fn shader_failure(
    files: &ShaderFiles,
    kernel: &KernelSource,
    texture: Option<&NodeFile>,
    log: &str,
    cause: &(dyn StdError + 'static),
) -> Error {
    let file = kernel.file;
    let color = kernel
        .color
        .map_or_else(String::new, |color| format!(" for {color}"));
    let Some(node) = texture else {
        let detail = format!("`{file}` does not compile{color}");
        return Error::new(ErrorKind::Shader, LOAD, detail)
            .with_shader_log(log)
            .caused_by(cause);
    };
    let (path, type_name) = (node.path(), node.type_name());
    let failed =
        format!("`{file}` does not compile{color} with the type `{type_name}` of `{path}`");
    if log.trim().is_empty() {
        return Error::new(ErrorKind::InvalidNode, LOAD, failed).caused_by(cause);
    }
    let passages = passages_of_user(log, files);
    let (advice, shown) = if !passages.is_empty() {
        ("", passages.as_str())
    } else if log.contains(AMBIGUOUS) {
        (CLASH, log)
    } else {
        ("", log)
    };
    let detail = format!("{failed}{advice}:\n{}", shortened(shown));
    Error::new(ErrorKind::InvalidNode, LOAD, detail).with_shader_log(log)
}

fn shortened(log: &str) -> String {
    let lines = log.trim_end().lines().map(|line| {
        if line.len() <= MAX_LINE_BYTES || line.trim_start().starts_with(PLACE) {
            return line.to_owned();
        }
        let kept = &line[..line.floor_char_boundary(MAX_LINE_BYTES)];
        format!("{kept}... ({} bytes)", line.len())
    });
    lines.collect::<Vec<_>>().join("\n")
}

fn passages_of_user(log: &str, files: &ShaderFiles) -> String {
    let own_directory = files.directory().file_name().and_then(|it| it.to_str());
    let mut passages: Vec<Vec<&str>> = Vec::new();
    for line in log.lines() {
        match passages.last_mut() {
            Some(passage) if !STARTS.iter().any(|start| line.starts_with(start)) => {
                passage.push(line);
            }
            _ => passages.push(vec![line]),
        }
    }
    passages.retain(|passage| {
        let mut before_notes = passage.iter().take_while(|line| !line.starts_with("note"));
        let place = before_notes.find_map(|line| line.trim_start().strip_prefix(PLACE));
        let is_of_user = place.is_some_and(|place| {
            !place.starts_with(WRAPPER) && own_directory.is_none_or(|own| !place.contains(own))
        });
        is_of_user && !passage[0].starts_with("warning")
    });
    passages.concat().join("\n").trim_end().to_owned()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Origin {
    Driver,
    Compiler,
}

fn origin(messages: &str, source: Option<&(dyn StdError + 'static)>) -> Origin {
    if messages.is_empty() && source.is_some() {
        Origin::Driver
    } else {
        Origin::Compiler
    }
}

fn load_failure(kind: slango::ErrorKind, origin: Origin, file: &str) -> Option<Error> {
    let error = |kind, detail| Some(Error::new(kind, LOAD, detail));
    match kind {
        slango::ErrorKind::Unsupported => error(
            ErrorKind::GpuUnsupported,
            format!("the GPU lacks a feature that `{file}` needs"),
        ),
        slango::ErrorKind::Compile if origin == Origin::Compiler => None,
        slango::ErrorKind::Backend | slango::ErrorKind::Compile => error(
            ErrorKind::GpuFailure,
            format!("the GPU does not take `{file}`"),
        ),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use std::error::Error as StdError;
    use std::path::{Path, PathBuf};
    use std::process::Command;

    use slang_compiler::GlobalSession;
    use tempfile::TempDir;

    use super::{
        CONSTANTS, KernelSource, Origin, PACKAGE, SOURCES, ShaderFiles, check, load_failure,
        origin, passages_of_user, shader_failure, wrapper,
    };
    use crate::ErrorKind;
    use crate::node::NodeFile;
    use crate::render::{ColorMode, DEBUG, WavelengthCount, texture_check};

    const PROBE: KernelSource = KernelSource {
        file: "probe.slang",
        body: r#"
ParameterBlock<ProbeInputs> inputs;
ParameterBlock<ProbeOutputs> outputs;

[shader("compute")]
[numthreads(1, 1, 1)]
void probe(uint3 thread : SV_DispatchThreadID)
{
    probeStage(inputs, outputs, thread.x);
}
"#,
        color: None,
    };

    const PROBE_IMPORTS: [&str; 5] = [
        CONSTANTS,
        "color.slang",
        "spectrum.slang",
        "scene.slang",
        "texture.slang",
    ];

    const STRIPES: &str = include_str!("testdata/stripes.slang");

    fn add_probe(files: &ShaderFiles) {
        let path = files.directory().join("soma/probe.slang");
        std::fs::write(path, include_str!("testdata/probe.slang")).unwrap();
    }

    fn write_node(name: &str, text: &str) -> (TempDir, PathBuf) {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join(name);
        std::fs::write(&path, text).unwrap();
        (directory, path)
    }

    fn compile(
        global: &GlobalSession,
        files: &ShaderFiles,
        kernel: &KernelSource,
        texture: Option<&NodeFile>,
    ) -> slang_compiler::Result<()> {
        let session = check::session(global, files).unwrap();
        check::compile(&session, files, kernel, texture)
    }

    #[test]
    fn shader_files_hold_every_source_until_they_are_dropped() {
        let files = ShaderFiles::new().unwrap();
        let directory = files.directory().to_owned();

        assert!(directory.join("soma").join(CONSTANTS).exists());
        for &(name, text) in SOURCES {
            let written = std::fs::read_to_string(directory.join("soma").join(name)).unwrap();
            assert_eq!(written, text, "{name}");
        }
        drop(files);
        assert!(!directory.exists());
    }

    #[cfg(unix)]
    #[test]
    fn shader_files_are_closed_to_other_users() {
        use std::os::unix::fs::PermissionsExt;

        let files = ShaderFiles::new().unwrap();
        let mode = files.directory().metadata().unwrap().permissions().mode();
        assert_eq!(mode & 0o077, 0, "{mode:o}");
    }

    #[test]
    fn shader_files_reject_a_directory_that_does_not_exist() {
        let parent = tempfile::tempdir().unwrap();
        let error = ShaderFiles::new_in(&parent.path().join("missing")).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::TemporaryFiles);
        assert!(error.source().is_some());
    }

    #[test]
    fn shader_files_reject_a_directory_that_can_leave_a_string_literal() {
        let parent = tempfile::tempdir().unwrap();
        let hostile = parent.path().join("a\"; b");
        std::fs::create_dir(&hostile).unwrap();
        let error = ShaderFiles::new_in(&hostile).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::TemporaryFiles);
    }

    #[test]
    fn wrapper_compiles_with_the_default_texture() {
        let global = GlobalSession::new().unwrap();
        let files = ShaderFiles::new().unwrap();
        add_probe(&files);
        compile(&global, &files, &PROBE, None).unwrap();
    }

    #[test]
    fn wrapper_compiles_with_the_texture_in_every_colour_type() {
        let global = GlobalSession::new().unwrap();
        let files = ShaderFiles::new().unwrap();
        let (_directory, path) = write_node("stripes.slang", STRIPES);
        let node = NodeFile::new(&path, "Stripes").unwrap();
        let spectral = (1..=8).map(|count| ColorMode::Spectral {
            wavelengths: WavelengthCount::new(count).unwrap(),
        });
        for color in std::iter::once(ColorMode::Rgb).chain(spectral) {
            for texture in [None, Some(&node)] {
                if let Err(error) = compile(&global, &files, &texture_check(color), texture) {
                    panic!("{color}: {error}");
                }
            }
        }
    }

    #[test]
    fn wrapper_compiles_with_node_files_that_have_hostile_names() {
        let global = GlobalSession::new().unwrap();
        let files = ShaderFiles::new().unwrap();
        add_probe(&files);
        for name in [
            "stripes.slang",
            "two words.slang",
            "it's; import evil;.slang",
            "$(id) {0} %s.slang",
            "*.slang",
            "#include <x>.slang",
            "\u{e9}\u{2028}\u{202e}.slang",
        ] {
            let (_directory, path) = write_node(name, STRIPES);
            let node = NodeFile::new(&path, "Stripes").unwrap();
            if let Err(error) = compile(&global, &files, &PROBE, Some(&node)) {
                panic!("{name:?}: {error}");
            }
        }
    }

    #[test]
    fn wrapper_reports_type_names_that_name_no_texture() {
        let global = GlobalSession::new().unwrap();
        let files = ShaderFiles::new().unwrap();
        add_probe(&files);
        let (_directory, path) = write_node("stripes.slang", STRIPES);
        for name in ["Missing", "struct", "float", "This", "_", "IColor", "Rgb"] {
            let node = NodeFile::new(&path, name).unwrap();
            assert!(
                compile(&global, &files, &PROBE, Some(&node)).is_err(),
                "{name}"
            );
        }
    }

    #[test]
    fn wrapper_uses_the_files_of_the_renderer_despite_others_of_the_same_name() {
        const DECOYS: &str = "SOMA_TEST_DECOYS";

        let Some(directory) = std::env::var_os(DECOYS) else {
            let directory = tempfile::tempdir().unwrap();
            std::fs::create_dir(directory.path().join(PACKAGE)).unwrap();
            for name in SOURCES.iter().map(|&(name, _)| name).chain([CONSTANTS]) {
                let decoy = directory.path().join(PACKAGE).join(name);
                std::fs::write(decoy, "#error decoy").unwrap();
                std::fs::write(directory.path().join(name), "#error decoy").unwrap();
            }
            let output = Command::new(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    "gpu::kernel::tests::wrapper_uses_the_files_of_the_renderer_despite_others_of_the_same_name",
                ])
                .env(DECOYS, directory.path())
                .current_dir(directory.path())
                .output()
                .unwrap();
            let text = String::from_utf8_lossy(&output.stdout);
            assert!(output.status.success(), "{text}");
            assert!(text.contains("1 passed"), "{text}");
            return;
        };

        let global = GlobalSession::new().unwrap();
        let files = ShaderFiles::new().unwrap();
        add_probe(&files);
        if let Err(error) = compile(&global, &files, &DEBUG, None) {
            panic!("{error}");
        }
        let elsewhere = tempfile::tempdir().unwrap();
        for parent in [Path::new(&directory), elsewhere.path()] {
            for name in PROBE_IMPORTS {
                let import = format!("import {PACKAGE}.{};", name.trim_end_matches(".slang"));
                let path = parent.join("stripes.slang");
                std::fs::write(&path, format!("{import}\n{STRIPES}")).unwrap();
                let node = NodeFile::new(&path, "Stripes").unwrap();
                if let Err(error) = compile(&global, &files, &PROBE, Some(&node)) {
                    panic!("{name} in {}: {error}", parent.display());
                }
            }
        }
    }

    #[test]
    fn wrapper_lets_a_node_file_import_a_neighbour_with_the_name_of_a_renderer_file() {
        let global = GlobalSession::new().unwrap();
        let files = ShaderFiles::new().unwrap();
        add_probe(&files);
        for name in SOURCES.iter().map(|&(name, _)| name).chain([CONSTANTS]) {
            let (directory, path) = write_node(
                "stripes.slang",
                &format!(
                    "import \"{name}\";\n{}",
                    STRIPES.replace("< 0.5", "< neighbour()")
                ),
            );
            let neighbour = "public float neighbour() { return 0.5; }";
            std::fs::write(directory.path().join(name), neighbour).unwrap();
            let node = NodeFile::new(&path, "Stripes").unwrap();
            if let Err(error) = compile(&global, &files, &PROBE, Some(&node)) {
                panic!("{name}: {error}");
            }
        }
    }

    #[test]
    fn origin_is_the_driver_only_for_a_source_without_messages() {
        let source = std::io::Error::other("the driver failed");
        assert_eq!(origin("", Some(&source)), Origin::Driver);
        assert_eq!(origin("", None), Origin::Compiler);
        assert_eq!(origin("error", Some(&source)), Origin::Compiler);
        assert_eq!(origin("error", None), Origin::Compiler);
    }

    #[test]
    fn load_failure_tells_the_gpu_the_node_file_and_the_renderer_apart() {
        use slango::ErrorKind::{Backend, Compile, Unsupported};

        use super::Origin::{Compiler, Driver};

        let files = ShaderFiles::new().unwrap();
        let cause = std::io::Error::other("it broke");
        let node = NodeFile::new(Path::new("/tmp/stripes.slang"), "Stripes").unwrap();
        for (kind, origin, with_node, without) in [
            (
                Backend,
                Driver,
                ErrorKind::GpuFailure,
                ErrorKind::GpuFailure,
            ),
            (
                Backend,
                Compiler,
                ErrorKind::GpuFailure,
                ErrorKind::GpuFailure,
            ),
            (
                Compile,
                Driver,
                ErrorKind::GpuFailure,
                ErrorKind::GpuFailure,
            ),
            (Compile, Compiler, ErrorKind::InvalidNode, ErrorKind::Shader),
            (
                Unsupported,
                Driver,
                ErrorKind::GpuUnsupported,
                ErrorKind::GpuUnsupported,
            ),
            (
                Unsupported,
                Compiler,
                ErrorKind::GpuUnsupported,
                ErrorKind::GpuUnsupported,
            ),
        ] {
            let shown = format!("{kind:?} {origin:?}");
            for (texture, expected) in [(Some(&node), with_node), (None, without)] {
                let error = load_failure(kind, origin, "probe.slang").unwrap_or_else(|| {
                    shader_failure(&files, &PROBE, texture, "error: it broke", &cause)
                });
                assert_eq!(error.kind(), expected, "{shown}");
                assert!(error.to_string().contains("probe.slang"), "{error}");
            }
        }
    }

    const NODE_ERROR: &str = "error[E1]: a mistake\n --> /tmp/stripes.slang:7:46\n7 | code\n";
    const FATAL_ERROR: &str = "fatal error[E2]: no file\n --> /tmp/stripes.slang:1:8\n";
    const IMPORT_ERROR: &str = "error[E1]: a mistake\n --> /tmp/limit.slang:2:1\n2 | code\n";
    const WRAPPER_ERROR: &str = "error[E3]: ambiguous\n --> soma_wrapper.slang:3:1\nnote: see this\n --> /tmp/stripes.slang:2:1\n";
    const NODE_WARNING: &str = "warning[E4]: unused\n --> /tmp/stripes.slang:5:2\n";

    #[test]
    fn passages_of_user_keeps_only_the_errors_in_files_of_the_user() {
        let files = ShaderFiles::new().unwrap();
        let own = files.directory().join("soma/view.slang");
        let own_error = format!("error[E3]: ambiguous\n --> {}:3:1\n", own.display());
        let expected = [NODE_ERROR, IMPORT_ERROR, FATAL_ERROR].concat();
        for (log, passages) in [
            (String::new(), ""),
            (format!("{NODE_WARNING}{WRAPPER_ERROR}"), ""),
            (format!("{own_error}fatal error[E4]: stopped\n"), ""),
            (
                [
                    NODE_WARNING,
                    NODE_ERROR,
                    WRAPPER_ERROR,
                    IMPORT_ERROR,
                    &own_error,
                    FATAL_ERROR,
                ]
                .concat(),
                expected.trim_end(),
            ),
        ] {
            assert_eq!(passages_of_user(&log, &files), passages, "{log}");
        }
    }

    #[test]
    fn shader_failure_keeps_the_whole_log() {
        let cause = std::io::Error::other("it broke");
        let node = NodeFile::new("/tmp/stripes.slang", "Stripes").unwrap();
        let files = ShaderFiles::new().unwrap();
        let log = [NODE_WARNING, NODE_ERROR, WRAPPER_ERROR].concat();
        for texture in [None, Some(&node)] {
            let error = shader_failure(&files, &PROBE, texture, &log, &cause);
            assert_eq!(error.shader_log(), Some(log.as_str()));
        }
        let error = shader_failure(&files, &PROBE, Some(&node), &log, &cause);
        assert!(
            error.to_string().ends_with(NODE_ERROR.trim_end()),
            "{error}"
        );
    }

    #[test]
    fn shader_failure_advises_to_rename_only_after_a_clash() {
        let cause = std::io::Error::other("it broke");
        let node = NodeFile::new("/tmp/stripes.slang", "Stripes").unwrap();
        let files = ShaderFiles::new().unwrap();
        let other = WRAPPER_ERROR.replace("ambiguous", "a mistake");
        for (log, has_advice) in [(WRAPPER_ERROR, true), (&other, false), (NODE_ERROR, false)] {
            let error = shader_failure(&files, &PROBE, Some(&node), log, &cause);
            let message = error.to_string();
            assert_eq!(message.contains("rename"), has_advice, "{message}");
            assert!(message.ends_with(log.trim_end()), "{message}");
        }
    }

    #[test]
    fn shader_failure_without_a_log_gives_the_cause_and_no_advice() {
        let cause = std::io::Error::other("it broke");
        let node = NodeFile::new("/tmp/stripes.slang", "Stripes").unwrap();
        let files = ShaderFiles::new().unwrap();
        let error = shader_failure(&files, &PROBE, Some(&node), "", &cause);
        assert_eq!(error.kind(), ErrorKind::InvalidNode);
        assert_eq!(
            error.to_string(),
            "cannot load a shader: `probe.slang` does not compile with the type `Stripes` of `/tmp/stripes.slang`"
        );
        assert_eq!(error.source().unwrap().to_string(), "it broke");
        assert_eq!(error.shader_log(), None);
    }

    #[test]
    fn wrapper_names_the_kernel_by_its_absolute_path() {
        let source = wrapper(Path::new("/tmp/example"), &PROBE, None);
        assert!(source.starts_with("import \"/tmp/example/soma/probe.slang\";\n"));
    }

    mod gpu {
        use slang_compiler::GlobalSession;
        use slango::{Buffer, Module};

        use super::{PROBE, STRIPES, add_probe, check, write_node};
        use crate::ErrorKind;
        use crate::gpu::{GpuContext, GpuOptions, REQUIRED};
        use crate::node::NodeFile;
        use crate::render::{ColorMode, WavelengthCount, texture_check};

        const COLOR1: [f32; 4] = [0.25, 0.5, 0.75, 1.0];
        const COLOR2: [f32; 4] = [4.0, 3.0, 2.0, 1.0];
        const UNTOUCHED: [f32; 4] = [0.0; 4];

        fn context() -> GpuContext {
            let context = GpuContext::new(&GpuOptions::default()).unwrap();
            add_probe(&context.files);
            context
        }

        fn run(context: &GpuContext, module: &Module) -> Vec<[f32; 4]> {
            let device = &context.device;
            let uvs = Buffer::from_slice(device, &[0.0_f32, 0.0, 0.75, 0.0, 1.25, 0.0]).unwrap();
            let colors = Buffer::<[f32; 4]>::zeroed(device, 4).unwrap();
            let counters = Buffer::<u32>::zeroed(device, 1).unwrap();
            module
                .kernel("probe")
                .unwrap()
                .call()
                .bind("inputs.uvs", &uvs)
                .set("inputs.color1", COLOR1)
                .set("inputs.color2", COLOR2)
                .set("inputs.count", 3_u32)
                .bind("outputs.colors", &colors)
                .bind("outputs.counters", &counters)
                .dispatch([4, 1, 1])
                .unwrap();
            assert_eq!(counters.read().unwrap(), [3]);
            colors.read().unwrap()
        }

        #[test]
        fn gpu_load_kernel_runs_with_the_type_of_a_node_file() {
            let context = context();
            let (_directory, path) = write_node("stripes.slang", STRIPES);
            let node = NodeFile::new(&path, "Stripes").unwrap();

            let with_node = context.load_kernel(&PROBE, Some(&node)).unwrap();
            let without = context.load_kernel(&PROBE, None).unwrap();

            assert_eq!(
                run(&context, &with_node),
                [COLOR1, COLOR2, COLOR1, UNTOUCHED]
            );
            assert_eq!(run(&context, &without), [COLOR1, COLOR1, COLOR1, UNTOUCHED]);
        }

        #[test]
        fn gpu_load_kernel_compiles_again_only_after_the_node_file_changed() {
            let context = context();
            let (_directory, path) = write_node("stripes.slang", STRIPES);
            let node = NodeFile::new(&path, "Stripes").unwrap();
            let kernel = |module: &Module| std::ptr::from_ref(module.kernel("probe").unwrap());

            let first = context.load_kernel(&PROBE, Some(&node)).unwrap();
            let second = context.load_kernel(&PROBE, Some(&node)).unwrap();
            assert_eq!(kernel(&first), kernel(&second));

            std::fs::write(&path, STRIPES.replace("< 0.5", ">= 0.5")).unwrap();
            let changed = context.load_kernel(&PROBE, Some(&node)).unwrap();
            assert_eq!(run(&context, &changed), [COLOR2, COLOR1, COLOR2, UNTOUCHED]);
        }

        #[test]
        fn gpu_load_kernel_compiles_again_after_a_change_in_an_imported_file() {
            let context = context();
            let (directory, path) = write_node(
                "stripes.slang",
                &format!(
                    "import \"limit.slang\";\n{}",
                    STRIPES.replace("0.5", "LIMIT")
                ),
            );
            let limit = |value: &str| {
                let text = format!("public static const float LIMIT = {value};\n");
                std::fs::write(directory.path().join("limit.slang"), text).unwrap();
            };
            let node = NodeFile::new(&path, "Stripes").unwrap();
            limit("0.5");
            let first = context.load_kernel(&PROBE, Some(&node)).unwrap();
            assert_eq!(run(&context, &first), [COLOR1, COLOR2, COLOR1, UNTOUCHED]);
            limit("0.1");
            let second = context.load_kernel(&PROBE, Some(&node)).unwrap();
            assert_eq!(run(&context, &second), [COLOR1, COLOR2, COLOR2, UNTOUCHED]);
        }

        #[test]
        fn gpu_load_kernel_keeps_one_module_for_each_colour_type() {
            let context = context();
            let (directory, path) = write_node(
                "stripes.slang",
                &format!("import \"limit.slang\";\n{STRIPES}"),
            );
            let limit = |value: &str| {
                let text = format!("public static const float LIMIT = {value};\n");
                std::fs::write(directory.path().join("limit.slang"), text).unwrap();
            };
            limit("0.5");
            let node = NodeFile::new(&path, "Stripes").unwrap();
            let spectral = |count| ColorMode::Spectral {
                wavelengths: WavelengthCount::new(count).unwrap(),
            };
            let kernels = [ColorMode::Rgb, spectral(4), spectral(8)].map(texture_check);
            let load = |texture| {
                kernels
                    .iter()
                    .map(|kernel| context.load_kernel(kernel, texture).unwrap())
                    .collect::<Vec<Module>>()
            };
            let kernel =
                |module: &Module| std::ptr::from_ref(module.kernel("checkTexture").unwrap());
            let mut kept = Vec::new();
            for texture in [None, Some(&node)] {
                let first = load(texture);
                kept = load(texture);
                for (row, one) in first.iter().enumerate() {
                    for (column, other) in kept.iter().enumerate() {
                        let is_same = kernel(one) == kernel(other);
                        assert_eq!(is_same, row == column, "{row} {column} {texture:?}");
                    }
                }
            }
            limit("0.1");
            for (before, after) in kept.iter().zip(load(Some(&node))) {
                assert_ne!(kernel(before), kernel(&after));
            }
        }

        #[test]
        fn gpu_device_defines_the_macro_that_the_check_defines() {
            let text = "#if __VULKAN__ != 1\n#error the macro is missing\n#endif\n";
            let context = context();
            context
                .device
                .load_module_from_source("macros", text)
                .unwrap();
        }

        #[test]
        fn gpu_device_has_the_capabilities_that_the_check_uses() {
            let context = context();
            for capability in REQUIRED.iter().filter_map(|it| it.capability) {
                let text = format!(
                    "RWStructuredBuffer<float> output;\n[shader(\"compute\")]\n[numthreads(1, 1, 1)]\nvoid probe()\n{{\n__target_switch\n{{\ncase {capability}: output[0] = 1.0; return;\ncase spirv: static_assert(false, \"missing\"); return;\n}}\n}}\n"
                );
                let module = context.device.load_module_from_source("switch", &text);
                module.unwrap().kernel("probe").unwrap();
            }
        }

        #[test]
        fn gpu_load_checked_refuses_and_forgets_a_file_that_changed_after_the_check() {
            let context = context();
            let (directory, path) = write_node(
                "stripes.slang",
                &format!("import \"limit.slang\";\n{STRIPES}"),
            );
            let neighbour = directory.path().join("limit.slang");
            let limit = "public static const float LIMIT = 0.5;\n";
            std::fs::write(&neighbour, limit).unwrap();
            let node = NodeFile::new(&path, "Stripes").unwrap();
            let parameter = "public uniform float hidden;\n";
            let global = GlobalSession::new().unwrap();
            let spectral = texture_check(ColorMode::default());
            for (changed, kernel) in [
                (&path, &PROBE),
                (&neighbour, &PROBE),
                (&path, &spectral),
                (&neighbour, &spectral),
            ] {
                let before = std::fs::read_to_string(changed).unwrap();
                let sources = check::list_sources(&global, &context.files, kernel, &node).unwrap();
                assert!(sources.is_some());
                std::fs::write(changed, format!("{before}{parameter}")).unwrap();
                let error = context
                    .load_checked(&global, kernel, &node, sources)
                    .unwrap_err();
                assert_eq!(error.kind(), ErrorKind::InvalidNode);
                assert!(error.to_string().contains("changed while"), "{error}");
                assert!(context.kernels.borrow().is_empty());
                std::fs::write(changed, before).unwrap();
            }
            context.load_kernel(&PROBE, Some(&node)).unwrap();
            std::fs::write(&neighbour, parameter).unwrap();
            let error = context.load_kernel(&PROBE, Some(&node)).unwrap_err();
            assert!(error.to_string().contains("`hidden`"), "{error}");
        }

        #[cfg(unix)]
        #[test]
        fn gpu_load_kernel_follows_a_link_that_changes() {
            use std::os::unix::fs::symlink;

            let context = context();
            let (directory, _) = write_node("a.slang", STRIPES);
            let write = |name: &str, text: String| {
                std::fs::write(directory.path().join(name), text).unwrap();
            };
            write("b.slang", STRIPES.replace("< 0.5", ">= 0.5"));
            write("h.slang", format!("uniform float hidden;\n{STRIPES}"));
            let path = directory.path().join("current.slang");
            let link = |target: &str| {
                drop(std::fs::remove_file(&path));
                symlink(target, &path).unwrap();
            };
            let node = NodeFile::new(&path, "Stripes").unwrap();
            link("a.slang");
            let first = context.load_kernel(&PROBE, Some(&node)).unwrap();
            assert_eq!(run(&context, &first), [COLOR1, COLOR2, COLOR1, UNTOUCHED]);
            link("b.slang");
            let second = context.load_kernel(&PROBE, Some(&node)).unwrap();
            assert_eq!(run(&context, &second), [COLOR2, COLOR1, COLOR2, UNTOUCHED]);
            link("h.slang");
            let error = context.load_kernel(&PROBE, Some(&node)).unwrap_err();
            assert!(error.to_string().contains("`hidden`"), "{error}");

            link("a.slang");
            let global = GlobalSession::new().unwrap();
            let sources = check::list_sources(&global, &context.files, &PROBE, &node).unwrap();
            link("h.slang");
            let error = context
                .load_checked(&global, &PROBE, &node, sources)
                .unwrap_err();
            assert!(error.to_string().contains("changed while"), "{error}");
        }

        #[test]
        fn gpu_load_kernel_reports_a_broken_node_file_and_a_broken_kernel() {
            let context = context();
            let (_directory, path) = write_node("broken.slang", "public struct Stripes {");
            let node = NodeFile::new(&path, "Stripes").unwrap();

            let error = context.load_kernel(&PROBE, Some(&node)).unwrap_err();
            assert_eq!(error.kind(), ErrorKind::InvalidNode);

            let kernel = super::KernelSource {
                file: "missing.slang",
                body: PROBE.body,
                color: None,
            };
            let error = context.load_kernel(&kernel, None).unwrap_err();
            assert_eq!(error.kind(), ErrorKind::Shader);
        }
    }
}
