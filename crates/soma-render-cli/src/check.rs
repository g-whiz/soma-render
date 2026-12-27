use std::io::{self, Write as _};

use clap::Args;
use soma_render::render::{Kernel, check_lights, check_materials};

use crate::Failure;
use crate::kernel::KernelArguments;
use crate::render::show_warning;
use crate::scene::SceneArguments;

#[derive(Args)]
pub(crate) struct CheckArguments {
    #[command(flatten)]
    pub(crate) scene: SceneArguments,
    #[command(flatten)]
    pub(crate) kernel: KernelArguments,
}

pub(crate) fn check(arguments: &CheckArguments) -> Result<(), Failure> {
    let kernel = arguments.kernel.kernel()?;
    let nodes = arguments.scene.nodes()?;
    let scene = arguments.scene.read()?;
    print("the scene can be read")?;
    if arguments.scene.replaces_materials() {
        print("the materials were not checked, because --default-material replaces them")?;
    } else {
        check_materials(&scene, kernel).map_err(Failure::Renderer)?;
        print("the renderer supports the materials of all visible instances")?;
    }
    let shaders = if let Kernel::PathTracing(settings) = kernel {
        for warning in check_lights(&scene).map_err(Failure::Renderer)? {
            show_warning(&warning);
        }
        print("the renderer supports the lights")?;
        format!("for {}", settings.color)
    } else {
        print("the lights were not checked, because the debug kernel does not use them")?;
        "for the debug kernel".to_owned()
    };
    nodes.check(kernel).map_err(Failure::Renderer)?;
    let with = if arguments.scene.replaces_nodes() {
        " with the node file"
    } else {
        ""
    };
    print(&format!("the shaders compile{with} {shaders}"))
}

fn print(line: &str) -> Result<(), Failure> {
    let mut output = io::stdout().lock();
    writeln!(output, "{line}").map_err(Failure::Output)
}
