use std::collections::BTreeMap;
use std::path::Path;

use slang_compiler::reflection::ProgramLayout;
use slang_compiler::{
    CompileTarget, CompilerOptions, Component, GlobalSession, LinkedProgram, MatrixLayoutMode,
    Module, ParameterCategory, Session, Target, Toggle,
};

use super::{
    KernelSource, PACKAGE, ShaderFiles, WRAPPER, shader_failure, shortened, texture_choice,
    texture_import, wrapper,
};
use crate::gpu::REQUIRED;
use crate::node::{LINK_TIME_TYPE, NodeFile, invalid};
use crate::render::ColorMode;
use crate::{Error, ErrorKind, Result};

const START: &str = "start the shader compiler";
const LIST: &str = "list the files that the shader compiler read";
const COMPILED_EXTENSION: &str = ".slang-module";
const ALIAS: &str = "soma_node_alias";

pub(crate) fn check(
    files: &ShaderFiles,
    kernels: &[KernelSource],
    texture: Option<&NodeFile>,
) -> Result<()> {
    let global = global_session()?;
    if let Some(node) = texture {
        check_node(&session(&global, files)?, files, kernels, node)?;
    }
    for kernel in kernels {
        compile(&session(&global, files)?, files, kernel, texture).map_err(|error| {
            let log = error.diagnostics().as_str();
            shader_failure(files, kernel, texture, log, &error)
        })?;
    }
    Ok(())
}

#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct Sources(BTreeMap<String, Option<Vec<u8>>>);

pub(super) fn list_sources(
    global: &GlobalSession,
    files: &ShaderFiles,
    kernel: &KernelSource,
    node: &NodeFile,
) -> Result<Option<Sources>> {
    let session = session(global, files)?;
    let loaded = load_wrapper(&session, files, kernel, Some(node));
    check_sources(&session, files)?;
    let Ok(module) = loaded else {
        return Ok(None);
    };
    let failed = |error| defect(LIST, &error);
    let mut texts = BTreeMap::new();
    for path in module.dependency_file_paths().map_err(failed)? {
        if let Some(path) = path.map_err(failed)? {
            texts.insert(path.to_owned(), std::fs::read(path).ok());
        }
    }
    Ok(Some(Sources(texts)))
}

pub(super) fn global_session() -> Result<GlobalSession> {
    GlobalSession::new().map_err(|error| defect(START, &error))
}

pub(super) fn session(global: &GlobalSession, files: &ShaderFiles) -> Result<Session> {
    let options = CompilerOptions::new().glsl_force_scalar_layout(Toggle::On);
    let target = REQUIRED
        .iter()
        .filter_map(|feature| feature.capability)
        .fold(Target::new(CompileTarget::Spirv), Target::capability)
        .options(options);
    Session::builder(global)
        .target(target)
        .define("__VULKAN__", "1")
        .matrix_layout_mode(MatrixLayoutMode::RowMajor)
        .search_path(files.directory())
        .build()
        .map_err(|error| defect(START, &error))
}

fn defect(operation: &'static str, error: &slang_compiler::Error) -> Error {
    let detail = "the compiler reported a failure";
    Error::new(ErrorKind::Shader, operation, detail).caused_by(error)
}

pub(super) fn check_node(
    session: &Session,
    files: &ShaderFiles,
    kernels: &[KernelSource],
    node: &NodeFile,
) -> Result<()> {
    let text = node.read_text()?;
    let (path, type_name) = (node.path(), node.type_name());
    for kernel in kernels {
        let is_used = belongs_to_kernel(session, files, kernel, type_name).map_err(|error| {
            let log = error.diagnostics().as_str();
            shader_failure(files, kernel, None, log, &error)
        })?;
        if is_used {
            return Err(invalid(format!(
                "the name `{type_name}` already belongs to Slang or to the renderer, so give the type of `{path}` another name"
            )));
        }
    }

    let broken = |error: slang_compiler::Error| {
        let log = error.diagnostics().as_str();
        if log.trim().is_empty() {
            return invalid(format!("the file `{path}` does not compile")).caused_by(&error);
        }
        invalid(format!(
            "the file `{path}` does not compile:\n{}",
            shortened(log)
        ))
        .with_shader_log(log)
    };
    let loaded = session.load_module_from_source("soma_node", path, &text);
    check_sources(session, files)?;
    let module = loaded.map_err(broken)?.into_value();
    let program = link(&module).map_err(broken)?;
    let declared = layout(session, &program).map_err(broken)?;
    check_parameters(node, declared)?;
    check_type(session, files, node, declared)?;

    let choice = texture_choice(files.directory(), node);
    let chosen = session.load_module_from_source("soma_node_type", "soma_node_type.slang", &choice);
    check_sources(session, files)?;
    chosen.map(drop).map_err(|error| {
        let log = error.diagnostics().as_str();
        if log.trim().is_empty() {
            let problem = format!("the type `{type_name}` of `{path}` cannot be used");
            return invalid(problem).caused_by(&error);
        }
        no_texture(node).with_shader_log(log)
    })
}

fn no_texture(node: &NodeFile) -> Error {
    invalid(format!(
        "the file `{}` has no public type `{}` that implements `ITexture`: the type exists, but it is not public, has type parameters, or does not implement the interface",
        node.path(),
        node.type_name()
    ))
}

fn belongs_to_kernel(
    session: &Session,
    files: &ShaderFiles,
    kernel: &KernelSource,
    name: &str,
) -> slang_compiler::Result<bool> {
    let directory = files.directory();
    let source = wrapper(directory, kernel, None) + &texture_import(directory);
    let color = kernel
        .color
        .map_or_else(String::new, ColorMode::shader_type);
    let module_name = format!("soma_names_of_{}{color}", kernel.file)
        .replace(|it: char| !it.is_ascii_alphanumeric(), "_");
    let module = session
        .load_module_from_source(&module_name, format!("{module_name}.slang"), &source)?
        .into_value();
    let program = link(&module)?;
    let declared = layout(session, &program)?;
    let mut parameters = declared.parameter_layouts();
    let is_parameter = parameters.any(|parameter| {
        let found = parameter.variable().and_then(|it| it.name().ok().flatten());
        found.is_some_and(|found| found == name)
    });
    Ok(is_parameter
        || declared
            .find_type_by_name(name)
            .is_ok_and(|it| it.is_some()))
}

fn check_sources(session: &Session, files: &ShaderFiles) -> Result<()> {
    let own_names = format!("{PACKAGE}/");
    for module in session
        .loaded_modules()
        .map_err(|error| defect(LIST, &error))?
    {
        let failed = |error| defect(LIST, &error);
        let Some(path) = module.file_path().map_err(failed)? else {
            continue;
        };
        if path.ends_with(COMPILED_EXTENSION) {
            return Err(invalid(format!(
                "the file `{path}` is a compiled module, which Slang uses in place of the source file even when it is out of date, so delete it or move it away"
            )));
        }
        let name = module.name().map_err(failed)?.unwrap_or_default();
        if name.starts_with(&own_names) && !Path::new(path).starts_with(files.directory()) {
            return Err(invalid(format!(
                "the file `{path}` is imported as `{name}`, but the names that start with `{own_names}` belong to the renderer, so move the file to a directory with another name"
            )));
        }
    }
    Ok(())
}

fn link(module: &Module) -> slang_compiler::Result<LinkedProgram> {
    Ok(module.link()?.into_value())
}

fn layout<'a>(
    session: &Session,
    program: &'a LinkedProgram,
) -> slang_compiler::Result<ProgramLayout<'a>> {
    Ok(program.layout(session.target_index(0)?)?.into_value())
}

fn check_parameters(node: &NodeFile, declared: ProgramLayout<'_>) -> Result<()> {
    let mut parameters = Vec::new();
    let mut constants = Vec::new();
    for parameter in declared.parameter_layouts() {
        let name = parameter.variable().and_then(|it| it.name().ok().flatten());
        let name = format!("`{}`", name.unwrap_or("(unnamed)"));
        let layout = parameter.type_layout();
        let category = layout.and_then(|it| it.parameter_category().ok().flatten());
        if category == Some(ParameterCategory::SpecializationConstant) {
            constants.push(name);
        } else {
            parameters.push(name);
        }
    }
    let (kind, noun, names) = if parameters.is_empty() {
        ("specialization constant", "constant", constants)
    } else {
        ("shader parameter", "parameter", parameters)
    };
    if names.is_empty() {
        return Ok(());
    }
    Err(invalid(format!(
        "the file `{}` declares or imports the {kind} {}, but the renderer sets no {noun} of a node file, so use a `static const` value",
        node.path(),
        names.join(", ")
    )))
}

fn check_type(
    session: &Session,
    files: &ShaderFiles,
    node: &NodeFile,
    declared: ProgramLayout<'_>,
) -> Result<()> {
    let (path, type_name) = (node.path(), node.type_name());
    let source = format!(
        "{}import \"{path}\";\ntypealias {ALIAS} = {type_name};\n",
        texture_import(files.directory())
    );
    let loaded = session.load_module_from_source(ALIAS, format!("{ALIAS}.slang"), &source);
    check_sources(session, files)?;
    let module = loaded.map_err(|error| {
        let problem = match declared.find_type_by_name(type_name) {
            Ok(None) => invalid(format!(
                "the file `{path}` has no type `{type_name}`, or a file that it imports declares the same name too"
            )),
            Ok(Some(_)) | Err(_) => no_texture(node),
        };
        problem.with_shader_log(error.diagnostics().as_str())
    })?;
    let unreadable = |error: slang_compiler::Error| {
        let problem = format!("the compiler cannot look up the type `{type_name}` of `{path}`");
        invalid(problem).caused_by(&error)
    };
    let program = link(&module.into_value()).map_err(unreadable)?;
    let aliased = layout(session, &program).map_err(unreadable)?;
    let Some(found) = aliased.find_type_by_name(ALIAS).map_err(unreadable)? else {
        return Err(no_texture(node));
    };
    let found = found.full_name().map_err(unreadable)?;
    let mut names = found.split(|it: char| !it.is_ascii_alphanumeric() && it != '_');
    if names.any(|name| name == LINK_TIME_TYPE) {
        return Err(invalid(format!(
            "the type `{type_name}` of `{path}` stands for `{LINK_TIME_TYPE}`, which is the texture that the file replaces"
        )));
    }
    Ok(())
}

fn load_wrapper(
    session: &Session,
    files: &ShaderFiles,
    kernel: &KernelSource,
    texture: Option<&NodeFile>,
) -> slang_compiler::Result<Module> {
    let source = wrapper(files.directory(), kernel, texture);
    let loaded = session.load_module_from_source("soma_wrapper", WRAPPER, &source)?;
    Ok(loaded.into_value())
}

pub(super) fn compile(
    session: &Session,
    files: &ShaderFiles,
    kernel: &KernelSource,
    texture: Option<&NodeFile>,
) -> slang_compiler::Result<()> {
    let module = load_wrapper(session, files, kernel, texture)?;
    let target = session.target_index(0)?;
    for entry_point in module.entry_points()? {
        let parts = [
            Component::Module(&module),
            Component::EntryPoint(&entry_point?),
        ];
        let program = session.compose(&parts)?.into_value().link()?.into_value();
        program.entry_point_code(0, target).map(drop)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::error::Error as StdError;
    use std::path::Path;
    use std::process::Command;

    use slang_compiler::reflection::{LayoutSize, TypeKind};
    use slang_compiler::{GlobalSession, MatrixLayoutMode, ParameterCategory};
    use tempfile::TempDir;

    use super::super::{CONSTANTS, SOURCES};
    use super::{
        KernelSource, ShaderFiles, Sources, check, layout, link, list_sources, load_wrapper,
        session,
    };
    use crate::node::NodeFile;
    use crate::render::{ColorMode, DEBUG, path, shader_constants, texture_check};
    use crate::{Error, ErrorKind, Result};

    const STRIPES: &str = include_str!("../testdata/stripes.slang");

    const BLEND: &str = include_str!("../testdata/blend.slang");
    const FILTER: &str = include_str!("../testdata/filter.slang");

    const PASS_ON: &str = r"
public struct PassOn<T : ITexture> : ITexture
{
    public static C evaluate<C : IColor>(TextureInputs inputs, SurfacePoint point, C.Domain domain)
    {
        return T.evaluate<C>(inputs, point, domain);
    }
}
";

    fn kernels() -> [KernelSource; 4] {
        [
            DEBUG,
            path(ColorMode::Rgb),
            path(ColorMode::default()),
            texture_check(ColorMode::default()),
        ]
    }

    struct Nodes {
        directory: TempDir,
        files: ShaderFiles,
    }

    impl Nodes {
        fn new() -> Self {
            Self {
                directory: tempfile::tempdir().unwrap(),
                files: ShaderFiles::new().unwrap(),
            }
        }

        fn write(&self, name: &str, text: impl AsRef<[u8]>) {
            std::fs::write(self.directory.path().join(name), text).unwrap();
        }

        fn check_type(&self, text: impl AsRef<[u8]>, type_name: &str) -> Result<()> {
            self.write("node.slang", text);
            let path = self.directory.path().join("node.slang");
            let node = NodeFile::new(path, type_name)?;
            check(&self.files, &kernels(), Some(&node))
        }

        fn check(&self, text: impl AsRef<[u8]>) -> Result<()> {
            self.check_type(text, "Stripes")
        }

        fn message(&self, error: &Error) -> String {
            assert_eq!(error.kind(), ErrorKind::InvalidNode, "{error}");
            let directory = self.directory.path().to_str().unwrap();
            error.to_string().replace(directory, "/nodes")
        }

        fn problem(&self, text: impl AsRef<[u8]>) -> String {
            self.message(&self.check(text).unwrap_err())
        }
    }

    #[test]
    fn check_accepts_the_kernels_without_a_node_file() {
        check(&ShaderFiles::new().unwrap(), &kernels(), None).unwrap();
    }

    #[test]
    fn check_accepts_a_node_file_with_values_functions_and_imports() {
        let nodes = Nodes::new();
        nodes.write("half.slang", "public static const float HALF = 0.5;\n");
        let with_limit = STRIPES.replace("< 0.5", "< limit()");
        let helper = "float limit() { return SCALE * HALF; }\nstatic const float SCALE = 1.0;\n";
        let modules = SOURCES.iter().map(|(name, _)| {
            let name = name.trim_end_matches(".slang");
            format!("import soma.{name};\n")
        });
        for text in [
            STRIPES.to_owned(),
            format!("\u{feff}{}", STRIPES.replace('\n', "\r\n")),
            format!("import \"half.slang\";\n{with_limit}{helper}"),
            format!("{}{STRIPES}", modules.collect::<String>()),
        ] {
            let result = nodes.check(&text);
            assert!(result.is_ok(), "{text}\n{result:?}");
        }
    }

    #[test]
    fn check_reports_a_mistake_at_its_line_in_the_file_of_the_user() {
        let nodes = Nodes::new();
        for (from, to, position, text) in [
            ("frac(position)", "frac(position", "8:41", "unexpected"),
            (
                "inputs.tiling",
                "inputs.scale",
                "7:46",
                "'scale' is not a member",
            ),
            (
                "SurfacePoint point",
                "float2 point",
                "5:21",
                "does not match interface requirement",
            ),
            (
                "static C evaluate",
                "static float3 evaluate",
                "5:26",
                "does not match interface requirement",
            ),
            (
                " evaluate<",
                " sample<",
                "3:25",
                "required interface member 'evaluate'",
            ),
            (
                "import soma.texture;",
                "import soma.textures;",
                "1:8",
                "cannot open file",
            ),
        ] {
            assert!(STRIPES.contains(from));
            let error = nodes.check(STRIPES.replace(from, to)).unwrap_err();
            let message = nodes.message(&error);
            let start =
                "cannot use a node file: the file `/nodes/node.slang` does not compile:\nerror";
            assert!(message.starts_with(start), "{message}");
            assert!(
                message.contains(&format!("/nodes/node.slang:{position}")),
                "{message}"
            );
            assert!(message.contains(text), "{message}");
            let log = error.shader_log().unwrap();
            assert!(error.to_string().ends_with(log.trim_end()), "{log}");
            assert!(StdError::source(&error).is_none());
        }
    }

    #[test]
    fn check_reports_a_mistake_in_a_file_that_the_node_file_imports() {
        let nodes = Nodes::new();
        nodes.write("half.slang", "public static const float HALF = nothing;\n");
        let message = nodes.problem(format!("import \"half.slang\";\n{STRIPES}"));
        assert!(message.contains("/nodes/half.slang:1:34"), "{message}");
    }

    #[test]
    fn check_reports_a_type_that_is_missing_or_does_not_fit() {
        let nodes = Nodes::new();
        let missing = "cannot use a node file: the file `/nodes/node.slang` has no type `Stripes`, or a file that it imports declares the same name too";
        for text in [String::new(), STRIPES.replace("Stripes", "Stripe")] {
            assert_eq!(nodes.problem(text), missing);
        }
        let private = STRIPES
            .replace("public struct", "struct")
            .replace("public static", "static")
            + "public static const int OTHER = 1;\n";
        for text in [
            STRIPES.replace(" : ITexture", ""),
            STRIPES.replace("struct Stripes", "struct Stripes<T>"),
            private,
        ] {
            let error = nodes.check(text).unwrap_err();
            let message = nodes.message(&error);
            assert!(
                message.contains("no public type `Stripes` that implements `ITexture`"),
                "{message}"
            );
            assert!(!message.contains("soma_node_"), "{message}");
            let log = error.shader_log().unwrap();
            assert!(log.contains("soma_node_"), "{log}");
        }
    }

    #[test]
    fn check_rejects_the_name_of_a_type_of_the_renderer_or_of_slang() {
        let nodes = Nodes::new();
        for (name, text) in [
            ("Checker", STRIPES.replace("Stripes", "Checker")),
            ("Checker", "import soma.texture;".to_owned()),
            ("SurfacePoint", STRIPES.to_owned()),
            ("float", STRIPES.to_owned()),
            ("Film", STRIPES.replace("Stripes", "Film")),
            ("Ray", STRIPES.replace("Stripes", "Ray")),
            ("ViewSettings", STRIPES.replace("Stripes", "ViewSettings")),
            ("inputs", STRIPES.replace("Stripes", "inputs")),
            ("SpectrumRecord", STRIPES.to_owned()),
            ("Spectral", STRIPES.replace("Stripes", "Spectral")),
            ("Lobe", STRIPES.replace("Stripes", "Lobe")),
            (
                "SpecularAlbedo",
                STRIPES.replace("Stripes", "SpecularAlbedo"),
            ),
            ("Microfacets", STRIPES.replace("Stripes", "Microfacets")),
        ] {
            let message = nodes.message(&nodes.check_type(text, name).unwrap_err());
            assert!(
                message.contains(&format!("the name `{name}` already belongs to")),
                "{message}"
            );
        }
    }

    fn compiled(files: &ShaderFiles, text: &str) -> Vec<u8> {
        let global = GlobalSession::new().unwrap();
        let session = session(&global, files).unwrap();
        let module = session.load_module_from_source("node", "node.slang", text);
        let module = module.unwrap().into_value();
        module.serialize().unwrap().as_bytes().to_vec()
    }

    #[test]
    fn check_rejects_a_compiled_module_that_slang_would_use_in_place_of_a_source() {
        let nodes = Nodes::new();
        let expected = |name: &str| {
            format!(
                "cannot use a node file: the file `/nodes/{name}.slang-module` is a compiled module, which Slang uses in place of the source file even when it is out of date, so delete it or move it away"
            )
        };
        let half = |value: &str| format!("public static const float HALF = {value};\n");
        let importing = format!(
            "import \"half.slang\";\n{}",
            STRIPES.replace("< 0.5", "< HALF")
        );
        nodes.write("half.slang", half("0.5"));
        nodes.write("half.slang-module", compiled(&nodes.files, &half("2.0")));
        assert_eq!(nodes.problem(&importing), expected("half"));
        assert_eq!(
            nodes.problem(importing.replace("HALF;", "HALF")),
            expected("half")
        );

        nodes.check(STRIPES).unwrap();
        let old = compiled(&nodes.files, &STRIPES.replace("< 0.5", "< 2.0"));
        nodes.write("node.slang-module", old);
        assert_eq!(nodes.problem(STRIPES), expected("node"));
        nodes.write("node.slang-module", "not a module");
        nodes.check(STRIPES).unwrap();
    }

    #[test]
    fn check_uses_the_modules_of_the_renderer_whatever_is_beside_the_node_file() {
        const BESIDE: &str = "SOMA_TEST_BESIDE";

        let Some(directory) = std::env::var_os(BESIDE) else {
            let nodes = Nodes::new();
            std::fs::create_dir(nodes.directory.path().join("soma")).unwrap();
            let constants = shader_constants();
            for (name, text) in SOURCES.iter().copied().chain([(CONSTANTS, &*constants)]) {
                let compiled = compiled(&nodes.files, text);
                nodes.write(&format!("soma/{name}"), "#error decoy");
                nodes.write(&format!("soma/{name}-module"), compiled);
            }
            let output = Command::new(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    "gpu::kernel::check::tests::check_uses_the_modules_of_the_renderer_whatever_is_beside_the_node_file",
                ])
                .env(BESIDE, nodes.directory.path())
                .current_dir(nodes.directory.path())
                .output()
                .unwrap();
            let text = String::from_utf8_lossy(&output.stdout);
            assert!(output.status.success(), "{text}");
            assert!(text.contains("1 passed"), "{text}");
            return;
        };

        let files = ShaderFiles::new().unwrap();
        let global = GlobalSession::new().unwrap();
        for kernel in [DEBUG, path(ColorMode::default())] {
            let session = session(&global, &files).unwrap();
            load_wrapper(&session, &files, &kernel, None).unwrap();
            let modules: String = session
                .loaded_modules()
                .unwrap()
                .filter_map(|module| {
                    let name = module.name().unwrap()?.strip_prefix("soma/")?;
                    Some(format!("import soma.{name};\n"))
                })
                .collect();
            assert!(modules.lines().count() > 8, "{modules}");
            let node_path = Path::new(&directory).join("node.slang");
            std::fs::write(&node_path, modules + STRIPES).unwrap();
            let node = NodeFile::new(node_path, "Stripes").unwrap();
            check(&files, &[kernel], Some(&node)).unwrap();
        }
    }

    #[test]
    fn check_rejects_a_file_with_the_name_of_a_module_of_the_renderer() {
        let nodes = Nodes::new();
        std::fs::create_dir(nodes.directory.path().join("soma")).unwrap();
        for name in ["light", "debug", "extra"] {
            nodes.write(
                &format!("soma/{name}.slang"),
                "public static const int OWN = 1;\n",
            );
        }
        let global = GlobalSession::new().unwrap();
        for (kernel, name) in [
            (DEBUG, "light"),
            (DEBUG, "extra"),
            (path(ColorMode::Rgb), "debug"),
        ] {
            let node_path = nodes.directory.path().join("node.slang");
            let node = NodeFile::new(node_path, "Stripes").unwrap();
            let expected = format!("soma/{name}.slang` is imported as `soma/{name}");
            for import in [format!("soma.{name}"), format!("\"soma/{name}.slang\"")] {
                nodes.write("node.slang", format!("import {import};\n{STRIPES}"));
                let checked = check(&nodes.files, std::slice::from_ref(&kernel), Some(&node));
                let listed = list_sources(&global, &nodes.files, &kernel, &node).map(drop);
                for error in [checked.unwrap_err(), listed.unwrap_err()] {
                    assert_eq!(error.kind(), ErrorKind::InvalidNode, "{import}");
                    assert!(error.to_string().contains(&expected), "{error}");
                }
            }
        }

        nodes.write(
            "soma/node.slang",
            format!("import \"extra.slang\";\n{STRIPES}"),
        );
        let node_path = nodes.directory.path().join("soma/node.slang");
        let node = NodeFile::new(node_path, "Stripes").unwrap();
        check(&nodes.files, &[DEBUG], Some(&node)).unwrap();
    }

    #[test]
    fn check_rejects_every_shader_parameter_with_its_name() {
        let nodes = Nodes::new();
        nodes.write("half.slang", "public uniform float hidden;\n");
        for (declaration, name) in [
            ("uniform float extra;", "`extra`"),
            ("uniform float scene;", "`scene`"),
            ("float implicit;", "`implicit`"),
            ("RWStructuredBuffer<float> extra;", "`extra`"),
            (
                "struct P { float x; };\nParameterBlock<P> extra;",
                "`extra`",
            ),
            ("cbuffer Extra { float x; }", "`Extra`"),
            ("import \"half.slang\";", "`hidden`"),
            (
                "uniform float first;\nuniform float second;",
                "`first`, `second`",
            ),
        ] {
            let message = nodes.problem(format!("{declaration}\n{STRIPES}"));
            let expected = format!("the shader parameter {name}, but");
            assert!(message.contains(&expected), "{declaration}: {message}");
        }
    }

    #[test]
    fn check_rejects_a_type_that_stands_for_the_texture_of_the_scene() {
        let nodes = Nodes::new();
        let extern_type =
            "import soma.texture;\npublic extern struct SceneTexture : ITexture = Checker;\n";
        let import = "import soma.texture;\nimport soma.debug;\n";
        nodes.write(
            "far.slang",
            format!("{import}public typealias Far = SceneTexture;\n"),
        );
        nodes.write(
            "stripes.slang",
            format!("{import}public typealias Stripes = SceneTexture;\n"),
        );
        for text in [
            format!("{extern_type}public typealias Stripes = SceneTexture;"),
            format!("{import}public typealias Stripes = SceneTexture;"),
            format!(
                "{import}public typealias Other = SceneTexture;\npublic typealias Stripes = Other;"
            ),
            "import \"far.slang\";\npublic typealias Stripes = Far;".to_owned(),
            "__exported import \"stripes.slang\";".to_owned(),
            format!("{import}{PASS_ON}public typealias Stripes = PassOn<SceneTexture>;"),
        ] {
            let message = nodes.problem(&text);
            assert!(
                message.contains("`Stripes` of `/nodes/node.slang` stands for `SceneTexture`"),
                "{text}: {message}"
            );
        }
    }

    #[test]
    fn check_rejects_an_alias_whose_name_an_import_declares_too() {
        let nodes = Nodes::new();
        let import = "import soma.texture;\nimport soma.debug;\n";
        nodes.write(
            "far.slang",
            format!(
                "{import}public typealias Far = SceneTexture;\npublic typealias Stripes = Far;\n"
            ),
        );
        let message = nodes.problem("import \"far.slang\";\npublic typealias Stripes = Far;");
        assert!(message.contains("stands for `SceneTexture`"), "{message}");
        nodes.write("far.slang", "public struct Stripes {}\n");
        let message = nodes.problem("__exported import \"far.slang\";\n".to_owned() + STRIPES);
        assert!(
            message.contains("a file that it imports declares the same name too"),
            "{message}"
        );
    }

    #[test]
    fn check_accepts_a_type_whose_name_an_import_uses_for_itself() {
        let nodes = Nodes::new();
        nodes.write(
            "other.slang",
            "struct Stripes { int x; }\npublic float limit() { return 0.5; }\n",
        );
        let text = STRIPES.replace("< 0.5", "< limit()");
        nodes.check(format!("import other;\n{text}")).unwrap();
    }

    #[test]
    fn check_shows_the_lines_of_the_user_when_only_a_kernel_finds_the_mistake() {
        let nodes = Nodes::new();
        let recursive = STRIPES.replace(
            "        bool",
            "        if (position > 9.0)\n            return Stripes.evaluate<C>(inputs, point, domain);\n        bool",
        );
        let error = nodes.check(recursive).unwrap_err();
        let message = nodes.message(&error);
        let start = "cannot load a shader: `debug.slang` does not compile with the type `Stripes` of `/nodes/node.slang`:\nerror";
        assert!(message.starts_with(start), "{message}");
        assert!(message.contains("/nodes/node.slang:"), "{message}");
        assert!(!message.contains("soma_wrapper"), "{message}");
        let log = error.shader_log().unwrap();
        for line in message.lines().skip(1) {
            let line = line.replace("/nodes", nodes.directory.path().to_str().unwrap());
            assert!(log.contains(&line), "{line}\n{log}");
        }
    }

    #[test]
    fn session_has_the_settings_of_the_device() {
        let files = ShaderFiles::new().unwrap();
        let global = GlobalSession::new().unwrap();
        let session = session(&global, &files).unwrap();
        let text = r"
struct Mixed { float first; float3 second; float2x3 matrix; }
#if __VULKAN__ == 1
StructuredBuffer<Mixed> values;
#endif
";
        let module = session.load_module_from_source("mixed", "mixed.slang", text);
        let program = link(&module.unwrap().into_value()).unwrap();
        let declared = layout(&session, &program).unwrap();
        let values = declared.parameter_layouts().next().unwrap();
        let mixed = values.type_layout().unwrap().element_type_layout().unwrap();
        let field = |position| mixed.field_layout(position).unwrap().unwrap();
        assert_eq!(
            field(1).offset(ParameterCategory::Uniform).amount,
            LayoutSize::Finite(4)
        );
        let matrix = field(2).type_layout().unwrap();
        assert_eq!(
            matrix.matrix_layout_mode().unwrap(),
            Some(MatrixLayoutMode::RowMajor)
        );
    }

    #[test]
    fn check_reads_the_code_that_the_device_compiles() {
        let nodes = Nodes::new();
        let only = |condition: &str, code: &str| format!("{condition}\n{code}\n#endif\n{STRIPES}");
        let message = nodes.problem(only("#ifdef __VULKAN__", "uniform float hidden;"));
        assert!(
            message.contains("the shader parameter `hidden`"),
            "{message}"
        );
        let message = nodes.problem(only("#ifdef __VULKAN__", "nothing;"));
        assert!(message.contains("/nodes/node.slang:2:"), "{message}");
        nodes.check(only("#ifndef __VULKAN__", "nothing;")).unwrap();
    }

    fn sources(
        files: &ShaderFiles,
        kernel: &KernelSource,
        node: &NodeFile,
    ) -> Result<Option<Sources>> {
        list_sources(&GlobalSession::new().unwrap(), files, kernel, node)
    }

    #[test]
    fn list_sources_notices_a_change_in_every_file_that_slang_reads() {
        for kernel in [DEBUG, texture_check(ColorMode::default())] {
            let nodes = Nodes::new();
            let text = format!("#include \"included.h\"\nimport imported;\n{STRIPES}");
            nodes.write("included.h", "static const float INCLUDED = 1.0;\n");
            nodes.write("imported.slang", "import nested;\n");
            nodes.write("nested.slang", "public static const float NESTED = 1.0;\n");
            nodes.write("node.slang", &text);
            let node = NodeFile::new(nodes.directory.path().join("node.slang"), "Stripes").unwrap();
            let list = || sources(&nodes.files, &kernel, &node).unwrap();
            let mut before = list();
            assert!(before.is_some());
            assert_eq!(list(), before);
            for (index, name) in ["node.slang", "included.h", "imported.slang", "nested.slang"]
                .into_iter()
                .enumerate()
            {
                let path = nodes.directory.path().join(name);
                let text = std::fs::read_to_string(&path).unwrap();
                let more = format!("{text}static const float MORE{index} = 1.0;\n");
                std::fs::write(&path, more).unwrap();
                let after = list();
                let shown = format!("{name} with {}", kernel.file);
                assert!(after.is_some() && after != before, "{shown}");
                std::fs::rename(&path, nodes.directory.path().join("away")).unwrap();
                assert!(list().is_none(), "{shown}");
                std::fs::rename(nodes.directory.path().join("away"), &path).unwrap();
                before = after;
            }
        }
    }

    #[cfg(unix)]
    #[test]
    fn list_sources_follows_links_and_the_search_of_slang() {
        use std::os::unix::fs::symlink;

        let nodes = Nodes::new();
        let directory = nodes.directory.path();
        let limit = |value: &str| format!("public static const float LIMIT = {value};\n");
        let text = format!("import my_limit;\n{STRIPES}");
        for version in ["v1", "v2"] {
            std::fs::create_dir(directory.join(version)).unwrap();
            nodes.write(&format!("{version}/node.slang"), &text);
            nodes.write(&format!("{version}/my-limit.slang"), limit("0.5"));
        }
        let link = |target: &str, name: &str| {
            drop(std::fs::remove_file(directory.join(name)));
            symlink(target, directory.join(name)).unwrap();
        };
        link("v1", "current");
        let node = NodeFile::new(directory.join("current/node.slang"), "Stripes").unwrap();
        let mut before = sources(&nodes.files, &DEBUG, &node).unwrap();
        assert!(before.is_some());
        let mut expect_change = |what: &str| {
            let after = sources(&nodes.files, &DEBUG, &node).unwrap();
            assert!(after.is_some() && after != before, "{what}");
            before = after;
        };
        link("v2", "current");
        expect_change("a folder link");
        nodes.write("other.slang", limit("0.2"));
        link("../other.slang", "v2/my-limit.slang");
        expect_change("a file became a link");
        nodes.write("v2/my_limit.slang", limit("0.1"));
        expect_change("a name that Slang prefers");

        link("../v1/node.slang", "v2/node.slang");
        assert!(sources(&nodes.files, &DEBUG, &node).unwrap().is_some());
        nodes.write("v2/node.slang-module", compiled(&nodes.files, STRIPES));
        let error = sources(&nodes.files, &DEBUG, &node).unwrap_err();
        let message = nodes.message(&error);
        assert!(
            message.contains("node.slang-module` is a compiled module"),
            "{message}"
        );
    }

    #[test]
    fn check_uses_the_capabilities_that_every_supported_gpu_has() {
        let nodes = Nodes::new();
        let limit = |with: &str, without: &str| {
            format!(
                "{}float limit()\n{{\n__target_switch\n{{\ncase spvRayQueryKHR: {with} return 0.5;\ncase spirv: {without} return 0.5;\n}}\n}}\n",
                STRIPES.replace("< 0.5", "< limit()")
            )
        };
        let failure = "static_assert(false, \"wrong branch\");";
        let path = nodes.directory.path().join("node.slang");
        let node = NodeFile::new(path, "Stripes").unwrap();
        for kernel in kernels() {
            nodes.write("node.slang", limit("", failure));
            let kernel = std::slice::from_ref(&kernel);
            check(&nodes.files, kernel, Some(&node)).unwrap();
            nodes.write("node.slang", limit(failure, ""));
            let error = check(&nodes.files, kernel, Some(&node)).unwrap_err();
            assert!(error.to_string().contains("wrong branch"), "{error}");
        }
    }

    #[test]
    fn check_shows_a_mistake_that_a_kernel_finds_in_an_imported_file_without_advice() {
        let nodes = Nodes::new();
        nodes.write(
            "helper.slang",
            "public float limit() { return count(4); }\nfloat count(int n) { return n <= 0 ? 0.5 : count(n - 1); }\n",
        );
        let text = STRIPES.replace("< 0.5", "< limit()");
        let message = nodes.problem(format!("import helper;\n{text}"));
        assert!(message.contains("/nodes/helper.slang:2"), "{message}");
        assert!(!message.contains("rename"), "{message}");
    }

    #[test]
    fn check_names_a_specialization_constant() {
        let message = Nodes::new().problem(format!(
            "[vk::constant_id(7)] const float LIMIT = 0.5;\n{STRIPES}"
        ));
        assert!(
            message.contains("the specialization constant `LIMIT`, but"),
            "{message}"
        );
    }

    #[test]
    fn check_shortens_a_long_line_in_the_text_but_not_in_the_log() {
        let long = "x".repeat(100_000);
        let text = STRIPES.replace("inputs.tiling.x", &format!("inputs.scale.x /* {long} */"));
        let error = Nodes::new().check(text).unwrap_err();
        let message = error.to_string();
        assert!(message.contains("node.slang:7:46"), "{message}");
        assert!(message.len() < 4096, "{}", message.len());
        assert!(error.shader_log().unwrap().contains(&long));
    }

    #[test]
    fn kernels_take_only_parameter_blocks_and_system_values() {
        let files = ShaderFiles::new().unwrap();
        let global = GlobalSession::new().unwrap();
        for kernel in kernels() {
            let session = session(&global, &files).unwrap();
            let module = load_wrapper(&session, &files, &kernel, None).unwrap();
            let program = link(&module).unwrap();
            for parameter in layout(&session, &program).unwrap().parameter_layouts() {
                let kind = parameter.type_layout().unwrap().kind().unwrap();
                assert_eq!(kind, TypeKind::ParameterBlock, "{}", kernel.file);
            }
            let mut count = 0;
            for entry_point in module.entry_points().unwrap() {
                let program = entry_point.unwrap().link().unwrap().into_value();
                let declared = layout(&session, &program).unwrap();
                let entry_point = declared.entry_point_layouts().next().unwrap();
                for parameter in entry_point.parameter_layouts() {
                    let semantic = parameter.semantic_name().unwrap().unwrap_or_default();
                    assert!(
                        semantic.to_ascii_uppercase().starts_with("SV_"),
                        "{}: {semantic:?}",
                        kernel.file
                    );
                }
                count += 1;
            }
            assert!(count > 0, "{}", kernel.file);
        }
    }

    #[test]
    fn kernels_need_at_most_the_four_descriptor_sets_that_vulkan_guarantees() {
        const GUARANTEED_SETS: u64 = 4;
        const BINDLESS_SETS: u64 = 1;

        let files = ShaderFiles::new().unwrap();
        let global = GlobalSession::new().unwrap();
        for kernel in kernels() {
            let session = session(&global, &files).unwrap();
            let module = load_wrapper(&session, &files, &kernel, None).unwrap();
            let program = link(&module).unwrap();
            let parameters = layout(&session, &program).unwrap().parameter_layouts();
            let sets: u64 = parameters
                .map(|parameter| {
                    let size = parameter
                        .type_layout()
                        .unwrap()
                        .size(ParameterCategory::SubElementRegisterSpace);
                    let LayoutSize::Finite(sets) = size.amount else {
                        panic!("{}: {size:?}", kernel.file);
                    };
                    sets
                })
                .sum();
            println!("{}: {sets} descriptor sets", kernel.file);
            assert!(sets > 0, "{}", kernel.file);
            assert!(
                sets + BINDLESS_SETS <= GUARANTEED_SETS,
                "{} needs {sets} descriptor sets and {BINDLESS_SETS} for bindless resources",
                kernel.file
            );
        }
    }

    #[test]
    fn check_escapes_the_control_characters_that_a_message_quotes() {
        let nodes = Nodes::new();
        let text = STRIPES.replace(
            "inputs.tiling.x",
            "inputs.scale.x /* \u{1b}[2J \u{202e} \t */",
        );
        let error = nodes.check(text.replace('\n', "\r\n")).unwrap_err();
        let message = nodes.message(&error);
        assert!(message.contains("/* \\u{1b}[2J \\u{202e}"), "{message}");
        assert!(!message.contains("\\r"), "{message}");
        assert!(message.lines().count() > 3, "{message}");
        assert!(error.shader_log().unwrap().contains('\u{1b}'));
    }

    #[test]
    fn check_names_the_colours_for_which_a_node_file_does_not_compile() {
        let nodes = Nodes::new();
        for (condition, color) in [
            ("C is Rgb", "spectral colours with 4 wavelengths"),
            ("!(C is Rgb)", "RGB colours"),
        ] {
            let assertion = format!("static_assert({condition}, \"wrong colours\");\n        bool");
            nodes.write("node.slang", STRIPES.replace("bool", &assertion));
            let path = nodes.directory.path().join("node.slang");
            let node = NodeFile::new(path, "Stripes").unwrap();
            let errors: Vec<Error> = [ColorMode::Rgb, ColorMode::default()]
                .map(|color| check(&nodes.files, &[texture_check(color)], Some(&node)))
                .into_iter()
                .filter_map(Result::err)
                .collect();
            assert_eq!(errors.len(), 1, "{errors:?}");
            let message = nodes.message(&errors[0]);
            let start = format!(
                "cannot load a shader: `texture_check.slang` does not compile for {color} with the type `Stripes` of `/nodes/node.slang`:\nerror"
            );
            assert!(message.starts_with(&start), "{message}");
            assert!(message.contains("wrong colours"), "{message}");
        }
    }

    #[test]
    fn check_accepts_a_node_file_that_mixes_colours() {
        Nodes::new().check_type(BLEND, "Blend").unwrap();
    }

    #[test]
    fn check_accepts_a_node_file_with_a_spectrum_of_its_own() {
        Nodes::new().check_type(FILTER, "Filter").unwrap();
    }

    #[test]
    fn check_rejects_a_table_with_fewer_than_two_samples() {
        let nodes = Nodes::new();
        let table = |samples: &str, count: usize| {
            let table = format!("TabulatedSpectrum<{count}> edge = {{500.0, 100.0, {samples}}};");
            FILTER.replace("Edge edge = {500.0};", &table)
        };
        nodes.check_type(table("{0.5, 1.0}", 2), "Filter").unwrap();
        let error = nodes.check_type(table("{0.5}", 1), "Filter").unwrap_err();
        let message = nodes.message(&error);
        assert_eq!(error.kind(), ErrorKind::InvalidNode);
        assert!(message.contains("needs at least two samples"), "{message}");
    }

    #[test]
    fn check_accepts_public_names_that_only_the_colours_of_the_renderer_use() {
        let nodes = Nodes::new();
        let names = ["SceneColor", "Spectral", "SigmoidSpectrum", "Lobe"];
        let helpers = names.map(|name| format!("public struct {name} {{ float x; }}\n"));
        nodes
            .check(format!("{STRIPES}{}", helpers.concat()))
            .unwrap();
    }

    #[test]
    fn check_accepts_public_names_that_only_the_modules_of_the_renderer_use() {
        let nodes = Nodes::new();
        for helper in [
            "public struct SceneBsdf { float x; }",
            "public struct OpenPbrBsdf<C : IColor> { C albedo; }",
            "public struct Microfacets { float width; }",
            "public interface ISurfaceBsdf<C : IColor> {}",
            "public struct SpecularAlbedo { float x; }",
            "public struct SceneData { float x; }",
        ] {
            let result = nodes.check(format!("{STRIPES}{helper}\n"));
            assert!(result.is_ok(), "{helper}\n{result:?}");
        }
    }

    #[test]
    fn check_rejects_a_type_that_stands_for_the_colours_of_the_scene() {
        let alias = "import soma.texture;\nimport soma.texture_check;\npublic typealias Stripes = SceneColor;";
        let message = Nodes::new().problem(alias);
        assert!(
            message.contains("no public type `Stripes` that implements `ITexture`"),
            "{message}"
        );
    }

    #[test]
    fn check_explains_a_public_name_that_the_renderer_uses_too() {
        let nodes = Nodes::new();
        for name in ["DebugInputs", "PathOutputs"] {
            let text = format!("{STRIPES}public struct {name} {{ float x; }}\n");
            let message = nodes.problem(&text);
            assert!(message.contains("so rename it"), "{message}");
            assert!(
                message.contains(&format!("ambiguous reference to '{name}'")),
                "{message}"
            );
            nodes
                .check(text.replace(&format!("public struct {name}"), &format!("struct {name}")))
                .unwrap();
            let without_public = text.replace("public ", "");
            let message = nodes.problem(&without_public);
            assert!(message.contains("so rename it"), "{message}");
            nodes.check(without_public.replace(name, "Helper")).unwrap();
        }
    }

    #[test]
    fn check_explains_a_public_function_that_the_renderer_has_too() {
        let nodes = Nodes::new();
        let text = format!(
            "import soma.texture_check;\n{STRIPES}public void textureCheckStage(TextureCheckInputs inputs, TextureCheckOutputs outputs, uint index) {{}}\n"
        );
        let message = nodes.problem(&text);
        assert!(message.contains("so rename it"), "{message}");
        assert!(message.contains("'textureCheckStage'"), "{message}");
        nodes
            .check(text.replace("void textureCheckStage", "void stage"))
            .unwrap();
    }

    #[test]
    fn check_blames_the_renderer_for_a_kernel_that_does_not_compile() {
        let nodes = Nodes::new();
        let view = nodes.files.directory().join("soma/view.slang");
        std::fs::write(view, "nothing;").unwrap();
        for result in [nodes.check(STRIPES), check(&nodes.files, &kernels(), None)] {
            let error = result.unwrap_err();
            assert_eq!(error.kind(), ErrorKind::Shader);
            assert_eq!(
                error.to_string(),
                "cannot load a shader: `debug.slang` does not compile"
            );
            assert!(error.shader_log().unwrap().contains("view.slang:1"));
        }
    }

    #[test]
    fn check_reports_a_file_that_is_not_text_or_not_there() {
        let nodes = Nodes::new();
        let message = nodes.problem(format!("{STRIPES}\0"));
        assert!(
            message.contains("contains a zero byte, so it is not Slang code"),
            "{message}"
        );
        let message = nodes.problem(b"\xff\xfe");
        assert!(
            message.contains("is not UTF-8, so it is not Slang code"),
            "{message}"
        );

        let node =
            NodeFile::new(Path::new("/tmp/no-such-directory/stripes.slang"), "Stripes").unwrap();
        let error = check(&nodes.files, &kernels(), Some(&node)).unwrap_err();
        assert!(nodes.message(&error).contains("cannot be read"), "{error}");
    }
}
