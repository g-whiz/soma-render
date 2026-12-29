# Soma Render

Soma Render is a free and open source path tracer for the GPU, written in Rust and Slang. It reads USD scenes and renders matte, glossy, metal, and glass surfaces in spectral or RGB colour. It is made first for graphics researchers, who can replace its checkerboard texture with their own type written in Slang.

![A smiling blue glass figure with short branches on its head and a curled tail shows rainbow colours along its edges.](https://raw.githubusercontent.com/g-whiz/soma-render/main/assets/renders/somi-glass.jpg)

This picture shows the mascot Somi as coloured glass with dispersion, rendered in spectral colour by Soma Render.

## Status

> [!WARNING]
> No crate and no binary is published, so the tool has to be built from source. The Rust API, the interface for Slang code, the command line, and the rendered images can change without notice.

## Crates

| Crate | Use it to |
| --- | --- |
| [`soma-render-cli`](https://github.com/g-whiz/soma-render/tree/main/crates/soma-render-cli) | Check and render USD scenes with the command-line tool `soma`. |
| [`soma-render-usd`](https://github.com/g-whiz/soma-render/tree/main/crates/soma-render-usd) | Read USD files into the scene model from a Rust program. |
| [`soma-render`](https://github.com/g-whiz/soma-render/tree/main/crates/soma-render) | Build, edit, and render scenes from a Rust program. |

## Requirements

The renderer is tested on Linux with the GNU C library and an NVIDIA GPU. To render, it needs the Vulkan loader `libvulkan.so.1` and a Vulkan driver with ray queries.

The first build downloads the crates that the workspace depends on and the source code of Slang, which takes about 310 MB on disk. It compiles Slang, so it takes much longer than later builds. After it, the directory `target` holds about 2.4 GB.

The build needs network access and these tools:

- Rust 1.99 or newer
- `git`
- CMake 3.22 or newer
- Ninja
- A C++20 compiler
- Python 3
- libclang

## Getting Started

Run these commands in the directory that will hold the clone:

```sh
# Download the source code.
git clone https://github.com/g-whiz/soma-render.git
# Enter the clone.
cd soma-render
# Build the workspace, which includes the command-line tool.
cargo build --release
```

This command, run in the root of the clone, renders a test scene of the repository to an OpenEXR file and a PNG preview:

```sh
target/release/soma render crates/soma-render-cli/tests/data/golden/scene.usda --output /tmp/scene.exr --preview /tmp/scene.png --resolution 800x450 --samples 1024
```

![Four rounded shapes with flat facets, in orange, blue, and gold, stand behind three green pyramids on a checkerboard floor.](https://raw.githubusercontent.com/g-whiz/soma-render/main/docs/images/first-render.png)

## Documentation

- The [roadmap](https://github.com/g-whiz/soma-render/blob/main/docs/design/roadmap.md) lists the milestones and what each one adds.
- The [architecture](https://github.com/g-whiz/soma-render/blob/main/docs/design/architecture.md) states the goals and the decisions behind the design.
- The [rendering core design](https://github.com/g-whiz/soma-render/blob/main/docs/design/rendering-core.md) describes the kernels, textures written in Slang, and every command and option of `soma`.
- The [scene and USD design](https://github.com/g-whiz/soma-render/blob/main/docs/design/scene-and-usd.md) describes the scene model and which parts of USD the reader supports.
- The [transmission design](https://github.com/g-whiz/soma-render/blob/main/docs/design/transmission.md) describes refraction, dispersion, and absorption in glass.
- The [research documents](https://github.com/g-whiz/soma-render/tree/main/docs/research) cover adaptive sampling, the features of the renderer Octane, and the file formats that studios use.
- The [agent instructions](https://github.com/g-whiz/soma-render/blob/main/AGENTS.md) hold the rules of the repository.

## Contributing

Issues and ideas are welcome, but [no outside code is accepted yet](https://github.com/g-whiz/soma-render/blob/main/docs/design/architecture.md#10-decisions-of-the-owner).

## Licence

Soma Render is licensed under the GNU General Public License, version 3 or any later version (`GPL-3.0-or-later`). The file [LICENSE](https://github.com/g-whiz/soma-render/blob/main/LICENSE) holds the text.
