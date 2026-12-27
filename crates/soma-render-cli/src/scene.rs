use std::io::{self, Write};
use std::path::PathBuf;

use clap::Args;
use soma_render::node::{NodeFile, NodeLibrary};
use soma_render::scene::{Scene, SceneTime, TimeCode};
use soma_render_usd::{Diagnostic, DroppedDiagnostics, ReadOptions, Strictness, read_scene};

use crate::Failure;

#[derive(Args)]
pub(crate) struct SceneArguments {
    /// The USD file with the scene
    scene: PathBuf,
    /// Replace the node NAME, such as `ND_checkerboard_color3`, by the type TYPE of the Slang file FILE
    #[arg(long, value_name = "NAME=FILE:TYPE", value_parser = parse_node)]
    node: Vec<NodeArgument>,
    /// Replace every material with the default one, which is a light grey
    #[arg(long)]
    default_material: bool,
    /// The time code at which animated values are read [default: the values without animation]
    #[arg(long, value_name = "CODE", allow_negative_numbers = true, value_parser = parse_time)]
    time: Option<TimeCode>,
    /// Leave out broken content of the scene instead of failing
    #[arg(long)]
    lenient: bool,
    /// Another directory from which the scene can open files, which can be repeated
    #[arg(long, value_name = "DIR")]
    asset_root: Vec<PathBuf>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct NodeArgument {
    name: String,
    file: PathBuf,
    type_name: String,
}

fn parse_node(text: &str) -> Result<NodeArgument, &'static str> {
    let parts = text.split_once('=').and_then(|(name, rest)| {
        let (file, type_name) = rest.rsplit_once(':')?;
        Some([name, file, type_name])
    });
    match parts {
        Some([name, file, type_name]) if ![name, file, type_name].contains(&"") => {
            Ok(NodeArgument {
                name: name.to_owned(),
                file: file.into(),
                type_name: type_name.to_owned(),
            })
        }
        _ => Err("it is not NAME=FILE:TYPE, such as ND_checkerboard_color3=stripes.slang:Stripes"),
    }
}

fn parse_time(text: &str) -> Result<TimeCode, String> {
    let value = text
        .parse()
        .map_err(|error: std::num::ParseFloatError| error.to_string())?;
    TimeCode::new(value).map_err(|error| error.to_string())
}

impl SceneArguments {
    pub(crate) fn nodes(&self) -> Result<NodeLibrary, Failure> {
        let mut nodes = NodeLibrary::new();
        for node in &self.node {
            NodeFile::new(&node.file, &node.type_name)
                .and_then(|file| nodes.replace(&node.name, file))
                .map_err(Failure::Renderer)?;
        }
        Ok(nodes)
    }

    pub(crate) fn replaces_materials(&self) -> bool {
        self.default_material
    }

    pub(crate) fn replaces_nodes(&self) -> bool {
        !self.node.is_empty()
    }

    pub(crate) fn read(&self) -> Result<Scene, Failure> {
        let outcome = read_scene(&self.scene, &read_options(self)).map_err(Failure::Scene)?;
        #[expect(
            let_underscore_drop,
            clippy::let_underscore_must_use,
            reason = "a failed write to standard error has no other stream to be reported on, and the result does not depend on it"
        )]
        let _ = write_diagnostics(
            &mut io::stderr().lock(),
            &outcome.diagnostics,
            outcome.dropped,
        );
        Ok(outcome.scene)
    }
}

fn read_options(arguments: &SceneArguments) -> ReadOptions {
    let mut options = ReadOptions::default();
    options.time = arguments.time.map_or(SceneTime::Default, SceneTime::At);
    options.asset_roots.clone_from(&arguments.asset_root);
    if arguments.lenient {
        options.strictness = Strictness::Lenient;
    }
    options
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

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    use clap::Parser as _;
    use soma_render::ErrorKind;
    use soma_render::scene::{SceneTime, TimeCode};
    use soma_render_usd::Strictness;

    use super::{NodeArgument, SceneArguments, parse_node, parse_time, read_options};
    use crate::check::CheckArguments;
    use crate::{Arguments, Command, Failure};

    fn arguments(more: &[&str]) -> SceneArguments {
        let given = [&["soma", "check", "a.usda"], more].concat();
        let Command::Check(CheckArguments { scene, .. }) = Arguments::parse_from(given).command
        else {
            panic!("the command is not `check`");
        };
        scene
    }

    #[test]
    fn read_options_follow_the_arguments() {
        let options = |more: &[&str]| read_options(&arguments(more));
        let default = options(&[]);
        assert_eq!(default.time, SceneTime::Default);
        assert_eq!(default.strictness, Strictness::Strict);
        assert_eq!(default.asset_roots, Vec::<PathBuf>::new());

        let changed = options(&[
            "--time",
            "-2.5",
            "--lenient",
            "--asset-root",
            "one",
            "--asset-root",
            "two",
        ]);
        assert_eq!(changed.time, SceneTime::At(TimeCode::new(-2.5).unwrap()));
        assert_eq!(changed.strictness, Strictness::Lenient);
        assert_eq!(changed.asset_roots, [Path::new("one"), Path::new("two")]);
    }

    #[test]
    fn parse_node_splits_at_the_first_equals_sign_and_the_last_colon() {
        let node = |name: &str, file: &str, type_name: &str| NodeArgument {
            name: name.to_owned(),
            file: file.into(),
            type_name: type_name.to_owned(),
        };
        for (text, expected) in [
            ("a=b.slang:C", node("a", "b.slang", "C")),
            ("a=C:/x=y/b.slang:C", node("a", "C:/x=y/b.slang", "C")),
            ("a=b c.slang:C D", node("a", "b c.slang", "C D")),
        ] {
            assert_eq!(parse_node(text), Ok(expected));
        }
        for text in [
            "",
            "a",
            "a=b.slang",
            "a=b.slang:",
            "=b.slang:C",
            "a=:C",
            "b.slang:C",
        ] {
            assert!(parse_node(text).is_err(), "{text}");
        }
    }

    #[test]
    fn nodes_rejects_an_unknown_name_and_a_second_file_for_a_name() {
        let stripes = "ND_checkerboard_color3=/tmp/stripes.slang:Stripes";
        let kind = |more: &[&str]| match arguments(more).nodes() {
            Ok(_) => None,
            Err(Failure::Renderer(error)) => Some(error.kind()),
            Err(failure) => panic!("{failure}"),
        };
        assert_eq!(kind(&[]), None);
        assert_eq!(kind(&["--node", stripes]), None);
        assert_eq!(
            kind(&["--node", stripes, "--node", stripes]),
            Some(ErrorKind::NodeAlreadyReplaced)
        );
        let unknown = "ND_image_color3=/tmp/stripes.slang:Stripes";
        assert_eq!(kind(&["--node", unknown]), Some(ErrorKind::UnknownNode));
        let invalid = "ND_checkerboard_color3=/tmp/stripes.txt:Stripes";
        assert_eq!(kind(&["--node", invalid]), Some(ErrorKind::InvalidNode));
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
