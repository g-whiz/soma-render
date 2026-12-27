use std::io::{self, Write as _};

use clap::Args;
use soma_render::render::check_materials;

use crate::Failure;
use crate::scene::SceneArguments;

#[derive(Args)]
pub(crate) struct CheckArguments {
    #[command(flatten)]
    pub(crate) scene: SceneArguments,
}

pub(crate) fn check(arguments: &CheckArguments) -> Result<(), Failure> {
    let nodes = arguments.scene.nodes()?;
    let scene = arguments.scene.read()?;
    print("the scene can be read")?;
    if arguments.scene.replaces_materials() {
        print("the materials were not checked, because --default-material replaces them")?;
    } else {
        check_materials(&scene).map_err(Failure::Renderer)?;
        print("the renderer supports the materials of all visible instances")?;
    }
    nodes.check().map_err(Failure::Renderer)?;
    print(if arguments.scene.replaces_nodes() {
        "the shaders compile with the node file"
    } else {
        "the shaders compile"
    })
}

fn print(line: &str) -> Result<(), Failure> {
    let mut output = io::stdout().lock();
    writeln!(output, "{line}").map_err(Failure::Output)
}
