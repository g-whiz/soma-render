use std::error::Error as StdError;
use std::path::Path;

use slango::Module;
use tempfile::TempDir;

use super::GpuContext;
use crate::node::{NodeFile, UNIMPORTABLE, importable_path};
use crate::{Error, ErrorKind, Result};

const WRITE: &str = "write the shaders to a temporary directory";
const LOAD: &str = "load a shader";

const PACKAGE: &str = "soma";

const SOURCES: [(&str, &str); 12] = [
    (
        "camera.slang",
        include_str!("../../slang/soma/camera.slang"),
    ),
    (
        "channel.slang",
        include_str!("../../slang/soma/channel.slang"),
    ),
    ("color.slang", include_str!("../../slang/soma/color.slang")),
    ("debug.slang", include_str!("../../slang/soma/debug.slang")),
    ("film.slang", include_str!("../../slang/soma/film.slang")),
    (
        "material.slang",
        include_str!("../../slang/soma/material.slang"),
    ),
    (
        "offset.slang",
        include_str!("../../slang/soma/offset.slang"),
    ),
    (
        "random.slang",
        include_str!("../../slang/soma/random.slang"),
    ),
    ("scene.slang", include_str!("../../slang/soma/scene.slang")),
    (
        "texture.slang",
        include_str!("../../slang/soma/texture.slang"),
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
        let directory = private_directory(&parent).map_err(failed)?;
        let package = directory.path().join(PACKAGE);
        std::fs::create_dir(&package).map_err(failed)?;
        for (name, text) in SOURCES {
            std::fs::write(package.join(name), text).map_err(failed)?;
        }
        Ok(Self { directory })
    }

    pub(crate) fn directory(&self) -> &Path {
        self.directory.path()
    }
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
}

pub(super) struct Loaded {
    node_text: Option<Vec<u8>>,
    module: Module,
}

impl GpuContext {
    pub(crate) fn load_kernel(
        &self,
        kernel: &KernelSource,
        texture: Option<&NodeFile>,
    ) -> Result<Module> {
        let source = wrapper(self.files.directory(), kernel, texture);
        let node_text = texture.map(NodeFile::read).transpose()?;
        if let Some(loaded) = self.kernels.borrow().get(&source)
            && loaded.node_text == node_text
        {
            return Ok(loaded.module.clone());
        }
        let module = self
            .device
            .load_module_from_source("soma_wrapper", &source)
            .map_err(|error| load_error(kernel, texture, &error))?;
        if still_reads(texture, node_text.as_deref()) {
            let loaded = Loaded {
                node_text,
                module: module.clone(),
            };
            self.kernels.borrow_mut().insert(source, loaded);
        }
        Ok(module)
    }
}

fn still_reads(texture: Option<&NodeFile>, node_text: Option<&[u8]>) -> bool {
    texture
        .map(NodeFile::read)
        .transpose()
        .is_ok_and(|text| text.as_deref() == node_text)
}

fn wrapper(directory: &Path, kernel: &KernelSource, texture: Option<&NodeFile>) -> String {
    let package = directory.join(PACKAGE);
    let kernel_file = package.join(kernel.file);
    let interface_file = package.join("texture.slang");
    let node = texture.map_or_else(String::new, |node| {
        format!(
            "import \"{}\";\nimport \"{}\";\nexport struct SceneTexture : ITexture = {};\n",
            interface_file.display(),
            node.path(),
            node.type_name()
        )
    });
    format!(
        "import \"{}\";\n{node}{}",
        kernel_file.display(),
        kernel.body
    )
}

fn load_error(kernel: &KernelSource, texture: Option<&NodeFile>, error: &slango::Error) -> Error {
    let origin = origin(error.diagnostics().as_str(), error.source());
    let (kind, detail) = load_failure(error.kind(), origin, kernel.file, texture);
    Error::new(kind, LOAD, detail).caused_by(error)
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

fn load_failure(
    kind: slango::ErrorKind,
    origin: Origin,
    file: &str,
    texture: Option<&NodeFile>,
) -> (ErrorKind, String) {
    match (kind, texture) {
        (slango::ErrorKind::Unsupported, _) => (
            ErrorKind::GpuUnsupported,
            format!("the GPU lacks a feature that `{file}` needs"),
        ),
        (slango::ErrorKind::Backend, _) => refused(file),
        (slango::ErrorKind::Compile, _) if origin == Origin::Driver => refused(file),
        (_, Some(node)) => (
            ErrorKind::InvalidNode,
            format!(
                "`{file}` does not compile with the type `{}` of `{}`",
                node.type_name(),
                node.path()
            ),
        ),
        (_, None) => (ErrorKind::Shader, format!("`{file}` does not compile")),
    }
}

fn refused(file: &str) -> (ErrorKind, String) {
    (
        ErrorKind::GpuFailure,
        format!("the GPU does not take `{file}`"),
    )
}

#[cfg(test)]
mod tests {
    use std::error::Error as StdError;
    use std::path::{Path, PathBuf};
    use std::process::Command;

    use slang_compiler::{CompileTarget, Component, GlobalSession, Session, Target};
    use tempfile::TempDir;

    use super::{
        KernelSource, Origin, PACKAGE, SOURCES, ShaderFiles, load_failure, origin, still_reads,
        wrapper,
    };
    use crate::ErrorKind;
    use crate::node::NodeFile;
    use crate::render::DEBUG;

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
    };

    const PROBE_IMPORTS: [&str; 3] = ["color.slang", "scene.slang", "texture.slang"];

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
        source: &str,
        entry_point: &str,
    ) -> slang_compiler::Result<usize> {
        let session = Session::builder(global)
            .target(Target::new(CompileTarget::Spirv).profile("spirv_1_5"))
            .search_path(files.directory())
            .build()?;
        let module = session
            .load_module_from_source("soma_wrapper", "soma_wrapper.slang", source)?
            .into_value();
        let entry_point = module.entry_point(entry_point)?;
        let program = session
            .compose(&[
                Component::Module(&module),
                Component::EntryPoint(&entry_point),
            ])?
            .into_value()
            .link()?
            .into_value();
        let code = program.entry_point_code(0, session.target_index(0)?)?;
        Ok(code.value.as_bytes().len())
    }

    #[test]
    fn shader_files_hold_every_source_until_they_are_dropped() {
        let files = ShaderFiles::new().unwrap();
        let directory = files.directory().to_owned();

        for (name, text) in SOURCES {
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
        let source = wrapper(files.directory(), &PROBE, None);
        assert!(compile(&global, &files, &source, "probe").unwrap() > 0);
    }

    #[test]
    fn wrapper_compiles_with_every_kernel_of_the_renderer() {
        let global = GlobalSession::new().unwrap();
        let files = ShaderFiles::new().unwrap();
        let (_directory, path) = write_node("stripes.slang", STRIPES);
        let node = NodeFile::new(&path, "Stripes").unwrap();
        for texture in [None, Some(&node)] {
            let source = wrapper(files.directory(), &DEBUG, texture);
            for entry_point in ["showChannel", "showView"] {
                if let Err(error) = compile(&global, &files, &source, entry_point) {
                    panic!("{entry_point}: {error}");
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
            let source = wrapper(files.directory(), &PROBE, Some(&node));
            if let Err(error) = compile(&global, &files, &source, "probe") {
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
            let source = wrapper(files.directory(), &PROBE, Some(&node));
            assert!(
                compile(&global, &files, &source, "probe").is_err(),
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
            for (name, _) in SOURCES {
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
        let source = wrapper(files.directory(), &DEBUG, None);
        if let Err(error) = compile(&global, &files, &source, "showChannel") {
            panic!("{error}");
        }
        let elsewhere = tempfile::tempdir().unwrap();
        for parent in [Path::new(&directory), elsewhere.path()] {
            for name in PROBE_IMPORTS {
                let import = format!("import {PACKAGE}.{};", name.trim_end_matches(".slang"));
                let path = parent.join("stripes.slang");
                std::fs::write(&path, format!("{import}\n{STRIPES}")).unwrap();
                let node = NodeFile::new(&path, "Stripes").unwrap();
                let source = wrapper(files.directory(), &PROBE, Some(&node));
                if let Err(error) = compile(&global, &files, &source, "probe") {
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
        for (name, _) in SOURCES {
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
            let source = wrapper(files.directory(), &PROBE, Some(&node));
            if let Err(error) = compile(&global, &files, &source, "probe") {
                panic!("{name}: {error}");
            }
        }
    }

    #[test]
    fn still_reads_notices_a_node_file_that_changed_or_is_gone() {
        let (_directory, path) = write_node("stripes.slang", "a");
        let node = NodeFile::new(&path, "Stripes").unwrap();
        assert!(still_reads(None, None));
        assert!(still_reads(Some(&node), Some(b"a")));

        std::fs::write(&path, "b").unwrap();
        assert!(!still_reads(Some(&node), Some(b"a")));

        std::fs::remove_file(&path).unwrap();
        assert!(!still_reads(Some(&node), Some(b"a")));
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
            let (found, detail) = load_failure(kind, origin, "probe.slang", Some(&node));
            assert_eq!(found, with_node, "{shown}");
            assert!(detail.contains("probe.slang"), "{detail}");
            assert_eq!(
                load_failure(kind, origin, "probe.slang", None).0,
                without,
                "{shown}"
            );
        }
    }

    #[test]
    fn wrapper_names_the_kernel_by_its_absolute_path() {
        let source = wrapper(Path::new("/tmp/example"), &PROBE, None);
        assert!(source.starts_with("import \"/tmp/example/soma/probe.slang\";\n"));
    }

    mod gpu {
        use slango::{Buffer, Module};

        use super::{PROBE, STRIPES, add_probe, write_node};
        use crate::ErrorKind;
        use crate::gpu::{GpuContext, GpuOptions};
        use crate::node::NodeFile;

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
        fn gpu_load_kernel_reports_a_broken_node_file_and_a_broken_kernel() {
            let context = context();
            let (_directory, path) = write_node("broken.slang", "public struct Stripes {");
            let node = NodeFile::new(&path, "Stripes").unwrap();

            let error = context.load_kernel(&PROBE, Some(&node)).unwrap_err();
            assert_eq!(error.kind(), ErrorKind::InvalidNode);

            let kernel = super::KernelSource {
                file: "missing.slang",
                body: PROBE.body,
            };
            let error = context.load_kernel(&kernel, None).unwrap_err();
            assert_eq!(error.kind(), ErrorKind::Shader);
        }
    }
}
