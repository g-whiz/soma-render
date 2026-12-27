use std::io::{self, Write as _};

use clap::Args;
use soma_render::render::check_materials;

use crate::Failure;
use crate::color::ColorArguments;
use crate::scene::SceneArguments;

#[derive(Args)]
pub(crate) struct CheckArguments {
    #[command(flatten)]
    pub(crate) scene: SceneArguments,
    #[command(flatten)]
    pub(crate) color: ColorArguments,
}

pub(crate) fn check(arguments: &CheckArguments) -> Result<(), Failure> {
    let color = arguments.color.mode()?;
    let nodes = arguments.scene.nodes()?;
    let scene = arguments.scene.read()?;
    print("the scene can be read")?;
    if arguments.scene.replaces_materials() {
        print("the materials were not checked, because --default-material replaces them")?;
    } else {
        check_materials(&scene).map_err(Failure::Renderer)?;
        print("the renderer supports the materials of all visible instances")?;
    }
    nodes.check(color).map_err(Failure::Renderer)?;
    let with = if arguments.scene.replaces_nodes() {
        " with the node file"
    } else {
        ""
    };
    print(&format!("the shaders compile{with} for {color}"))
}

fn print(line: &str) -> Result<(), Failure> {
    let mut output = io::stdout().lock();
    writeln!(output, "{line}").map_err(Failure::Output)
}
