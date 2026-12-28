# Rendering Core Design

| Field | Value |
| --- | --- |
| Status | Living document |
| Date | 2026-12-28 |
| Applies to | The GPU context, kernels, colour, user nodes, image output, and command-line tool, for `M1` |

## 1. Scope

This document specifies how `soma-render` turns a scene into an image on the GPU, and how the command-line tool `soma` drives it. It refines the proposals PRP-1 to PRP-3, PRP-6 to PRP-17, PRP-19, PRP-25, and PRP-28 of `docs/design/architecture.md`, which owns the labels `DEC-n`, `PRP-n`, `RSK-n`, and `OPQ-n`.

`docs/design/scene-and-usd.md` owns the scene model, the USD reader, the names of the crates, and the labels `SCN-n`. This document uses those types without defining them again.

`docs/design/transmission.md` specifies glass and owns the labels `TRN-n` and `TRQ-n`. It extends the lobes, the choice of a lobe, Russian roulette, and the path data of Section 9.

A paragraph labelled `COR-n` is a proposal that the owner has not decided. The unlabelled text, code blocks, and tables of Sections 3 to 14 are part of these proposals. Only what a cited `DEC` label states is decided. Section 15 lists the open questions, labelled `COQ-n`.

The Rust and Slang blocks illustrate the API, and no compiler has checked them. Where the code exists, it is authoritative. The blocks omit derives, documentation, and lint exceptions. A type shown without fields has private fields.

This document describes the finished design, including parts that do not exist yet. The section Project Status of `AGENTS.md` says what exists.

Besides the omissions that Sections 3 to 14 state, `M1` leaves out depth of field, motion blur, image textures on surfaces, opacity in the path tracer, denoising, rendering on several GPUs, updating a scene in place, and continuing a render from a file.

## 2. Terminology

This document adds these terms to those of `docs/design/architecture.md` and `docs/design/scene-and-usd.md`:

- pass: One run of a kernel over the whole region of the film. A pass of the path tracer adds one sample to each pixel.
- slot: The storage of one path. A pass has one slot for each pixel.
- throughput: The factor by which a path scales the light that it finds next.
- next-event estimation: Sampling a light directly from a surface point and testing whether it is visible.
- MIS: Multiple importance sampling, which combines several sampling techniques with weights that keep the result unbiased [VEACH1997].
- Russian roulette: Ending a path at random and scaling up the paths that survive, so that the expected value does not change.
- Sobol sequence: A sequence of points that covers the unit cube more evenly than independent random points do. Constants called direction numbers define it.
- Owen scrambling: A random permutation of the digits of a point that keeps the points of a Sobol sequence evenly spread and gives each point a uniform distribution.
- elementary interval: A box in the unit cube that takes one of $2^k$ equal parts of each axis, with a $k$ of its own for each axis.
- hero wavelength: The first wavelength that a path draws. The others are derived from it [WILKIE2014].
- colour matching functions: The functions $\bar{x}$, $\bar{y}$, and $\bar{z}$ of wavelength that define the colour space CIE XYZ.
- metameric pair: Two spectra that look the same under one light and different under another.
- colour type: The Slang type that carries light in a kernel. It is `Rgb` or `Spectral<N>`.
- colour build: A kernel compiled with one colour type.
- node file: A Slang file from a user that defines types for the renderer to use.
- wrapper: A small Slang module that the renderer generates to combine a kernel with its colour type and node file.
- furnace test: A test in which a scene is lit equally from every direction, so that the correct image is known.

## 3. Crates and Modules

COR-1. `soma-render` holds the renderer. These modules join `math` and `scene`:

| Module | Visibility | Contents |
| --- | --- | --- |
| `gpu` | public | `GpuContext`, `GpuOptions`, `adapters`, `Adapter`, `AdapterKind` |
| `render` | public | `RenderTarget`, `FilmSettings`, `Region`, `SamplingSettings`, `MaterialOverride`, `Render`, `PassStatus`, `Kernel` with the settings of each kernel, `View` with its parts, `Channel`, `ColorMode`, `WavelengthCount`, `CancelToken`, `Warning`, `check_materials`, `check_lights` |
| `node` | public | `NodeLibrary`, `NodeFile` |
| `output` | public | `RenderedImage`, `PreviewSource`, `ImagerSettings`, `write_exr`, `write_png`, `check_output_path` |
| `gpu::kernel` | private | Writing the Slang files, generating wrappers, and loading modules |
| `gpu::kernel::check` | private | Checking a node file and compiling the kernels on the CPU (COR-61) |
| `output::preview` | private | Mapping the image or a channel to the colours of the preview (COR-63) |
| `render::target` | private | `RenderTarget`, `FilmSettings`, `Region`, `SamplingSettings`, `MaterialOverride`, and `Channel`, which `render` exports, and their checks |
| `render::view` | private | `Kernel`, `DebugSettings`, `PathTracingSettings`, `View`, `SolidColoring`, and `WireframeBackground`, which `render` exports, and the studio lights |
| `render::path` | private | The wrapper of the path tracing kernel, its buffers, and the dispatches of a pass (COR-38) |
| `render::progress` | private | `CancelToken`, `PassStatus`, and `Warning`, which `render` exports |
| `render::problems` | private | The limited list of problems in an error (COR-43) |
| `render::color` | private | `ColorMode` and `WavelengthCount`, which `render` exports |
| `render::identifier` | private | The colours of identifiers (COR-24), for the views and for `output::preview` |
| `render::camera` | private | The film of the camera in the space of COR-15 |
| `render::upload` | private | Scene data on the GPU, and the allocation errors of COR-11 |
| `render::material` | private | Translating a `MaterialGraph` |
| `render::light` | private | Light records and size factors |
| `render::dome` | private | The images of the dome lights. The module `decode` reads an image file, `radiance` reads the pixels of a Radiance HDR file, and `distribution` computes the cumulative sums of COR-53 |
| `render::spectrum` | private | Fitting spectra to RGB, the coefficient table of COR-51, emission and blackbody spectra, the records of COR-32, and the constants of the film, also as Slang source (COR-2) |
| `render::albedo` | private | The tables of COR-74 and TRN-11 with their upload, and their constants for the shaders (COR-2) |
| `render::grid` | private | Interpolation between evenly spaced entries, for `render::spectrum` and `render::albedo`, and rounding to `f32` |
| `temporary` | private | The list of temporary files, and `remove_temporary_files`, which the root of the crate exports (COR-64) |

Every call to `slango` or `slang-rhi` is in `gpu` or `render`, which limits the effect of `RSK-2`. No public signature names a type of either crate.

COR-2. The Slang sources live in `crates/soma-render/slang/soma/`, one file for each concept:

| File | Contents |
| --- | --- |
| `color.slang` | `SpectrumRecord`, `INumbers`, `Numbers<N>`, `IColor`, `Rgb`, `Spectral<N>` |
| `color_matching.slang` | `Lobe`, the type of one term of the colour matching functions (COR-30) |
| `spectrum.slang` | `ISpectrum` and its implementations (COR-32) |
| `random.slang` | The scrambled Sobol sequences that give the random numbers (COR-42) |
| `scene.slang` | `SceneData`, and the functions that build a `SurfacePoint` from a hit |
| `camera.slang`, `tracer.slang`, `light.slang`, `bsdf.slang` | The interfaces and types of the stages |
| `direction.slang` | Local frames, and sampling of directions in a cone or a hemisphere |
| `offset.slang` | The offset of rays that leave a surface, the shift of hits away from edges, and the check of hits (COR-55) |
| `texture.slang` | `ITexture`, `Checker` |
| `material.slang` | The base colour, the inputs of the BSDF, and the emission of a material |
| `open_pbr.slang` | `OpenPbrBsdf`, the BSDF of COR-44 |
| `glass.slang` | `Glass`, the interface of glass and its compensation lobe (TRN-6, TRN-8, TRN-11) |
| `medium.slang` | `Medium`, the absorption and the index of the current medium (TRN-15) |
| `microfacet.slang` | `Microfacets`, the GGX lobe and its sampling, and the Fresnel term of a dielectric |
| `albedo.slang` | `SpecularAlbedo`, the tables of COR-74 and TRN-11 and their lookup |
| `channel.slang` | The one definition of each debug channel |
| `view.slang` | The views of the debug kernel (COR-24) |
| `film.slang` | `Film`, the check of each sample (COR-56), and the compensated sums of COR-19 |
| `debug.slang`, `path.slang` | The two kernels |

These files import one more, `constants.slang`, which is not in the source tree. `ShaderFiles` (COR-6) writes it from the values of `render::spectrum`, `render::light`, `render::dome`, `render::path`, and `render::albedo`. Examples are the D65 table, the terms of the colour matching functions, the matrix of COR-30, the illuminant codes of COR-32, the codes of the light shapes, the sizes of the albedo tables, and the smallest microfacet width. Each value therefore has one definition, in Rust.

COR-3. The renderer and the command-line tool have these dependencies. Their versions go into the workspace manifest, and their licences into `deny.toml`:

| Crate | Use | Licence |
| --- | --- | --- |
| `slango`, `slang-compiler`, `slang-rhi` 1.0 | `slango` for the GPU, `slang-compiler` for checking node files without a GPU, and `slang-rhi` for the kind of each adapter (COR-4) and for recognizing a failed allocation (COR-11) | MIT OR Apache-2.0, and Apache-2.0 WITH LLVM-exception for the `-sys` crates and `slang-src` |
| `exr`, without its default features | EXR files, for output and dome images | BSD-3-Clause |
| `image`, with the features `png` and `hdr` only | Writing PNG files, and reading the header of Radiance HDR files, whose pixels `render::dome` reads itself (COR-49) | MIT OR Apache-2.0 |
| `tempfile` | The directory of the Slang files, and the temporary files of COR-64 | MIT OR Apache-2.0 |
| `clap` | The command-line tool only | MIT OR Apache-2.0 |
| `signal-hook`, with the feature `iterator` only | The signals of COR-66, in the command-line tool on Unix only | MIT OR Apache-2.0 |

`slango` is used with `default-features = false` and the feature `rhi`. Its default feature is `wgpu`, and the two exclude each other.

## 4. GPU Context

### 4.1. Creating the Context

```rust
pub struct GpuContext { /* private */ }

#[non_exhaustive]
pub struct GpuOptions { pub adapter: Option<String> }

impl GpuContext {
    pub fn new(options: &GpuOptions) -> Result<Self>;
    pub fn adapter_name(&self) -> &str;
    pub fn adapter_kind(&self) -> AdapterKind;
}

#[non_exhaustive]
pub struct Adapter { pub name: String, pub kind: AdapterKind }
pub enum AdapterKind { Hardware, Software }

pub fn adapters() -> Result<Vec<Adapter>>;
```

COR-4. `GpuContext` owns the one `slango::Device` of the process, because creating a device can take seconds. `adapter` maps to `AdapterSelection::Name`, which matches part of a name, and `None` maps to `AdapterSelection::Default`. `new` returns `GpuUnsupported` when `ray_tracing_support` reports no acceleration structures or no ray queries.

When the driver of the hardware GPU does not load, Vulkan can offer only a software renderer. The library accepts one, and a caller learns of it from `adapter_kind`.

`adapters` returns `Software` for an adapter that `slang-rhi` lists as `AdapterType::Software`, and `Hardware` for every other type, including an unknown one. A context is `Hardware` only when that list has a hardware adapter with its name, so an adapter that the list lacks does not pass for a GPU.

COR-5. `GpuContext` and `Render` are neither `Send` nor `Sync`, because the objects of `slango` are neither. A caller that needs a responsive thread creates both on a worker thread. A `Scene`, a `CancelToken`, and a `RenderedImage` can cross threads.

### 4.2. Loading Kernels

COR-6. The library embeds its Slang files with `include_str!`. `slango` 1.0.0 has no import from memory, so the files have to exist on disk. The private type `ShaderFiles` in `gpu::kernel` writes them to a new directory from `tempfile` when it is created, and removes the directory when it is dropped.

`GpuContext` owns one `ShaderFiles` and passes its directory to `DeviceOptions::with_search_path`. `NodeLibrary::check` creates one of its own, so it needs no context and no GPU (COR-61).

COR-7. The renderer generates one wrapper for each kernel and combination of colour type and node file. It loads the wrapper with `Device::load_module_from_source`. This illustration shows the parts of a wrapper:

```slang
import "/tmp/soma-example/soma/path.slang";
import "/tmp/soma-example/soma/color.slang";
export struct SceneColor : IColor = Spectral<4>;
import "/tmp/soma-example/soma/texture.slang";
import "/tmp/nodes/stripes.slang";
export struct SceneTexture : ITexture = Stripes;
export struct SceneBsdf : ISceneBsdf = DefaultBsdf;

ParameterBlock<PathInputs> inputs;
ParameterBlock<PathOutputs> outputs;

[shader("compute")]
[numthreads(8, 8, 1)]
void shadow(uint3 group : SV_GroupID, uint thread : SV_GroupIndex)
{
    RayQueryTracer tracer = { inputs.scene };
    shadowStage(tracer, outputs.path, inputs.settings.threadIndex(group.xy, thread));
}
```

An entry point has no `uniform` parameters, so such values go into a constant buffer in a `ParameterBlock`. When the only other parameters of the wrapper are parameter blocks, slang-rhi on Vulkan binds these blocks to the wrong descriptor sets, so the shader writes nothing or crashes the process [SLANG-12349].

One function in `gpu::kernel` writes the lines that choose the node, so that little else has to change if link sessions of slang-rust replace the generated wrapper. That needs a release that has them (`DEC-20`).

The path tracing kernel declares `extern struct SceneColor : IColor`, and both kernels declare `extern struct SceneTexture : ITexture = Checker`. The debug kernel always uses `Rgb`, so its wrapper exports no `SceneColor`.

The path tracing kernel also declares `extern struct SceneBsdf : ISceneBsdf = DefaultBsdf` for its surfaces (COR-36). `ISceneBsdf` is an alias of `ISurfaceBsdf<SceneColor>`, and `DefaultBsdf` is one of `OpenPbrBsdf<SceneColor>`.

The wrapper of this kernel always exports `SceneBsdf`, because otherwise an export of that name in a node file would replace the BSDF without a message. The export uses the two aliases, so that a node file can have public helpers named `SceneColor`, `OpenPbrBsdf`, or `ISurfaceBsdf`. A test can export another type.

With this link-time form, the kernel code names one type, while generic entry points would pass type parameters through every function. If the form fails for a type, the wrapper can call a generic function instead, and no other file changes.

Each kernel has two blocks. `inputs` holds what the kernel only reads, and `outputs` holds the buffers that it writes, with the values that belong to them. The file of the kernel declares their types, such as `PathInputs` and `PathOutputs`. Each field is the constant buffer of one structure, such as `ConstantBuffer<SceneData> scene`.

Each block takes one descriptor set, and so would a `ParameterBlock` inside a block, but a `ConstantBuffer` inside a block takes none. slang-rhi can add one set for bindless resources, so a kernel needs at most three of the four bound sets that Vulkan guarantees.

`slango` requires that a call sets every value of each constant buffer that its entry point uses. Structures without resources, such as `PathSettings`, therefore have constant buffers of their own, so that each stage sets only the values that it needs.

These limits of Slang and of `slango` 1.0.0 shape the wrapper:

- The wrapper itself has to declare the entry points.
- The wrapper imports the files of the renderer by absolute path, and the kernel before the node file, because of the order in which Slang resolves an import.
- An import without `__exported` does not pass on the names that the imported file itself imports, so the wrapper imports `color.slang` when it names `IColor`, and `texture.slang` when it names `ITexture`.
- A resource, such as a buffer or an acceleration structure, has to be a parameter of its own or a field of a `ParameterBlock` or a `ConstantBuffer`, because `slango` refuses one in a plain structure, even inside a block.
- A structure used in a `ParameterBlock` does not inherit from anything, because that crashes the process.
- A module compiles all its compute pipelines when it loads, so each kernel has a wrapper of its own, and a context loads a kernel only for a render that uses it.

Slang resolves an import in this order:

1. A module that is already loaded under the same name.
2. The directory of the importing file. For a source without an absolute path, this is the working directory of the process. The wrapper is such a source, and a node file is not.
3. The search path.

With a relative import in the wrapper, a file in the working directory could therefore replace a kernel.

The files of the renderer import each other as `soma.name`, such as `soma.texture`, and the wrapper imports the kernel first. Only the two together load these names before Slang reads the node file. A file `soma/texture.slang` beside a node file then cannot replace the one of the renderer, and a node file can import a neighbour that has the same name as a file of the renderer.

This order does not protect a name that the kernel does not load as `soma.name`, such as `soma.debug`, which the wrapper imports by path. A file `soma/debug.slang` beside the node file would replace such a module without a message.

All module names that start with `soma/` therefore belong to the renderer. Slang names the module of `import soma.debug;` `soma/debug`, and that of an import in quotes by the text between the quotes. When a module has such a name and its file is outside the directory of COR-6, the renderer returns an `InvalidNode` error that names the file.

The rule does not cover an import whose text starts in another way, such as `import "./soma/debug.slang";`, or an `#include`, for which Slang reports only the path of the file.

COR-8. A context keeps each loaded module, because `slango` compiles every import again on each load. Without a node file, it uses the kept module whenever the text of the wrapper is the same. With one, each `Render::new` takes these steps:

1. The context loads the wrapper with `slang-compiler` in a new session and lists every file that Slang read, with its path and contents. A wrapper that does not compile gives no list.
2. When the context has a kept module for the same wrapper and the same list, it uses that module and skips the other steps.
3. The context runs steps 1 to 6 of COR-61 for this kernel, with its own `ShaderFiles`.
4. It loads the wrapper on the device.
5. It lists the files again. When this list is the same as the first, it keeps the module with the list. Otherwise it returns an `InvalidNode` error and keeps nothing, because Slang could have compiled a text that was not checked.

Slang searches for the files anew for each list and resolves symbolic links in the paths. A changed import or include therefore gives another list, and so does a link with a new target or a new file that Slang prefers.

The comparison in step 5 misses a change after the first list that is undone before the second.

### 4.3. Buffers

COR-9. Kernels read and write storage buffers of the element types `f32`, `u32`, `[f32; 4]`, and `[u32; 4]`, with one buffer for each quantity. `slango` checks these types at dispatch and needs no generated Rust structures for them. A record of several values occupies consecutive elements, and `scene.slang` holds the only code that decodes it.

`Buffer::write` replaces a whole buffer, so a value that changes for each dispatch goes into a constant buffer (COR-7) and is set with `Call::set`.

### 4.4. Submission and Waiting

COR-10. Each `Call::dispatch` of `slango` is one submission and returns before the GPU finishes. A pass ends with a `Buffer::read` of a small buffer, such as the number of invalid samples (COR-56), which waits for the GPU. The queued work is then at most one pass, and the renderer can report errors and cancel at that point.

### 4.5. Failures

COR-11. The renderer allocates every buffer of a render before the first pass. A failed allocation gives an error of `slango` with a `slang_rhi::Error` as its source. `slang-rhi` 1.0.0 returns the kind `Failed` for every Vulkan error, and never `OutOfMemory`.

The renderer therefore returns `OutOfGpuMemory` for `Failed` when the operation was creating a buffer or an acceleration structure, and for `OutOfMemory` after any operation.

The text of the error gives the bytes of the geometry buffers, of the dome images, and of the film, so that a user knows what to reduce (PRP-6). It names the acceleration structures without a size, because their sizes are not available.

A buffer above the largest size that `slango` accepts for the device gives `SceneTooLarge` for the geometry and the dome images, and `InvalidRenderTarget` for the film. The renderer creates these buffers before it builds the acceleration structures, because a scene with a buffer above that size could otherwise use up the memory first and give `OutOfGpuMemory`.

`slango` has no query for free memory, so the renderer cannot predict the failure. The driver can also place buffers in system memory, in which case the render is slow and gives no error.

COR-12. `slango` 1.0.0 does not identify a lost device. Any `Backend` error during a pass becomes `GpuFailure`, and every later call on that `Render` returns the same kind. To try again, the caller creates a new context. An image read before the failure stays valid, because it is in host memory.

## 5. Scene Data on the GPU

### 5.1. Upload

COR-13. `Render::new` uploads the meshes of the visible instances. A `Render` does not follow later edits, and `M1` does not read `Changes`, so a caller that edited the scene creates a new `Render` on the same context.

`SceneData` holds the acceleration structure `surfaces` and the buffers of this table:

| Buffer | Element | Contents |
| --- | --- | --- |
| `points`, `normals` | `f32` | Three values for each point or normal |
| `uvs` | `f32` | Two values for each UV |
| `triangles` | `[u32; 4]` | Three point indices, and the source face |
| `triangleSlots` | `u32` | The material slot of each triangle |
| `instances` | `[u32; 4]` | Two elements for each instance. The first holds the offsets in `points`, `triangles`, `normals`, and `uvs`. The second holds the offset in `instanceMaterials`, the `ObjectId`, the `InstanceId`, and flags for the presence and layout of normals and UVs |
| `normalTransforms` | `[f32; 4]` | Three rows of the inverse transpose of object to world, divided by its largest component |
| `instanceTransforms` | `[f32; 4]` | Three rows of object to world |
| `instanceMaterials` | `u32` | The `MaterialId` for each material slot of each distinct object, or 0 for the default material |
| `materialIndices` | `u32` | For each element of `instanceMaterials`, the index of its material in `materials` |
| `materials` | `[f32; 4]` | The parameters of Section 9.4, for the default material and then for each translated one. Each material has 13 elements, of which the last three belong to glass (TRN-20). Five of the 13 hold the coefficients of its colours (COR-33), which are 0 for the debug kernel |

Only the path tracer binds the lights and the tables of COR-74, so each of the two has a constant buffer of its own in `inputs` (COR-7). `LightTable` holds the number of lights and these buffers:

| Buffer | Element | Contents |
| --- | --- | --- |
| `records` | `[f32; 4]` | Six elements for the shape, position, orientation, and emission of each light. The record of a dome light with an image holds the index of that image in `domes` |
| `domes` | `[u32; 4]` | The offsets of each dome image in `domeTexels` and `domeRows`, and its width and height. The offset in `domeColumns` is that in `domeTexels` |
| `domeTexels` | `[f32; 4]` | The pixels of the dome images (COR-51) |
| `domeRows`, `domeColumns` | `u32` | The cumulative sums of COR-53 |

`SpecularAlbedo` holds the first table of COR-74 in the buffer `directional` and the second in `diffuseIntegral`, both with elements of `f32`. Its buffers `lost` and `lostIntegral` belong to glass (TRN-20).

An instance refers to its mesh directly, so there is no table of objects. An empty buffer is uploaded with one zeroed element. Meshes that share their arrays are uploaded once.

COR-14. Each distinct mesh has one opaque `Blas`, and each visible instance is one entry of the `Tlas`, whose ID is the index of the instance. Its two elements in `instances` start at twice that index. A hidden instance and an instance of a mesh without triangles are left out. `slango` rejects a `Tlas` without an instance, so a scene with nothing to show gets one placeholder triangle whose instance mask is 0, which no ray meets.

The number of distinct meshes has a limit that depends on the driver. `slango` 1.0.0 builds each `Blas` on its own, so each distinct mesh needs a submission and several memory allocations during the setup, and keeps at least one allocation for the whole render. A driver that allows only 4,096 allocations fails near that number of distinct meshes. Removing the limit needs a batch constructor in `slango`, and acceleration structures that share a buffer in `slang-rhi`.

The renderer returns `SceneTooLarge` for $2^{24}$ or more visible instances, which is the limit of an instance ID, and for a buffer of more than `u32::MAX` bytes. A device can have a lower limit for a storage buffer. Neither `slango` nor `slang-rhi` 1.0.0 reports that limit, so the renderer cannot detect a buffer that exceeds it.

### 5.2. Precision and Orientation

COR-15. The GPU works in a space with the axes of the world and its origin at the camera. The upload subtracts the camera position from each `f64` translation before it rounds to `f32` (SCN-7). `read_image` adds the camera position back to the `position` channel, which therefore shows world coordinates. The shader marks each pixel of that channel that shows a surface, so `read_image` leaves every other pixel at 0.

An instance transform that overflows after the subtraction, or that has no inverse after rounding, is an `InvalidValue` error.

COR-16. The geometric normal is computed in object space from the edges of the triangle, and then transformed with the inverse transpose of the instance transform. It stays on the front side under a mirrored transform (SCN-49), because for a front-side vector $v$ the product $(M^{-T} n) \cdot (M v)$ equals $n \cdot v$. A normal computed from world-space points would flip, so no code computes one that way.

A ray hits the front when its direction and this normal have a negative dot product.

The normal is zero for a triangle so narrow that the direction of its normal cannot be computed in `f32`. The depth of such a hit is still finite, which distinguishes it from a ray without a hit.

The shader computes the cross product for this normal without contraction, which would merge a product and a sum into one operation with one rounding. For a triangle that narrow, a contracted cross product can give a rounding error instead of zero, and normalizing that error gives a wrong normal of length 1.

COR-17. The shading normal is the interpolated normal, transformed in the same way, normalized, and flipped to the side of the geometric normal that the ray came from. A mesh without normals, or a normal of length zero, uses the geometric normal, flipped to that same side.

The flipped interpolated normal can still face away from the origin of the ray, for example at a silhouette. The hit then also uses the geometric normal, flipped in the same way, because a BSDF has no value for an outgoing direction below its surface. Both sides of every surface are shaded, whatever its `Sidedness`.

### 5.3. Camera

COR-18. The renderer ignores the `lens` of a camera (SCN-51). The film width is the horizontal aperture. The film height is that width times the ratio of image height to image width, so pixels are square, and the vertical aperture is not used.

Both aperture offsets shift the film. The clipping range limits the camera ray along the viewing axis.

The renderer measures the film with a focal length of 1. A camera is an `InvalidRenderTarget` error when a component of the corner, the width, or the height of the film exceeds $2^{18}$ in this measure. The limit leaves 6 of the 24 bits of an `f32` for the focal axis, so rounding cannot make the direction of a ray zero.

The limits of a ray are the clipping distances times the length of the direction before it is normalized, and they can become infinite. Vulkan permits this in a ray query. It requires a finite origin and direction, and limits that are not negative, not NaN, and in order (the rules 06348 to 06351 for `OpRayQueryInitializeKHR` in [VULKAN-SPIRV]).

`closestHit` therefore does not trace a ray whose direction is not finite. It does not trace a ray whose direction is zero either, and it reports no hit for both.

## 6. Render Target and Passes

### 6.1. Types

```rust
#[non_exhaustive]
pub struct RenderTarget {
    pub camera: CameraId,
    pub kernel: Kernel,
    pub film: FilmSettings,
    pub sampling: SamplingSettings,
    pub aovs: Vec<Channel>,
    pub material_override: MaterialOverride,
}
impl RenderTarget {
    pub fn new(camera: CameraId) -> Self;
}

#[non_exhaustive]
pub enum Kernel { Debug(DebugSettings), PathTracing(PathTracingSettings) }
impl Kernel {
    pub fn name(self) -> &'static str;
}

#[non_exhaustive]
pub struct FilmSettings { pub resolution: [NonZeroU32; 2], pub region: Option<Region> }
impl FilmSettings {
    pub fn check(self) -> Result<()>;
}
pub struct Region { pub offset: [u32; 2], pub size: [NonZeroU32; 2] }
#[non_exhaustive]
pub struct SamplingSettings { pub samples: NonZeroU32, pub seed: u32 }
impl SamplingSettings {
    pub fn check(self) -> Result<()>;
}
pub enum MaterialOverride { None, Default }

#[non_exhaustive]
pub struct DebugSettings { pub view: View }
#[non_exhaustive]
pub enum View {
    Channel(Channel),
    Solid { coloring: SolidColoring },
    Wireframe { background: WireframeBackground },
    Occlusion { distance: Option<f32> },
}
impl View {
    pub fn check(self) -> Result<()>;
}
pub enum SolidColoring { Material, Object, Random, Texture }
pub enum WireframeBackground { None, Solid(SolidColoring) }

#[non_exhaustive]
pub struct PathTracingSettings { pub color: ColorMode, pub max_depth: u32 }
impl PathTracingSettings {
    pub fn check(self) -> Result<()>;
}
pub enum ColorMode { Rgb, Spectral { wavelengths: WavelengthCount } }
pub struct WavelengthCount { /* private */ }
impl WavelengthCount {
    pub fn new(count: u32) -> Result<Self>;
    pub fn get(self) -> u32;
}
```

`RenderTarget::new` sets the default of every field but the camera. The default kernel is the debug kernel with the solid view, which differs from the default of `soma render` (COR-65).

COR-19. `FilmSettings` and `SamplingSettings` hold what both kernels use, each with one name and one default (PRP-2). The defaults are 1280 by 720 pixels, the whole image, 64 samples, seed 0, and no override.

`samples` is at most $2^{24}$, the largest count up to which an `f32` holds every integer, and a larger count is an `InvalidRenderTarget` error. The accumulation uses compensated summation, which keeps the rounding error of each addition and corrects the next one with it. The error of a sum is then about $2^{-23}$ of the sum of the absolute values, whatever the count. The shader marks these operations as `precise`, or else the compiler could remove the correction.

A region that is not completely inside the image is an `InvalidRenderTarget` error. So is an image with a side of more than 65,535 thread groups of 8 pixels, whatever its region. The buffer of a channel holds only the region, or the whole image without one, and a buffer of more than `u32::MAX` bytes gives the same error.

`max_depth` is at most 1,024, because each depth costs four dispatches even when no path is left (COR-39). A larger value is an `InvalidRenderTarget` error. With 0, the image shows only lights and emitting surfaces.

These methods find the errors without a GPU, and `soma render` calls them before it reads the scene:

- `FilmSettings::check` and `SamplingSettings::check` check the values above.
- `PathTracingSettings::check` checks the depth.
- `View::check` checks the distance of the occlusion view (COR-24).

`aovs` is empty by default, and a channel that it names twice is rendered once.

### 6.2. Rendering

```rust
pub struct Render<'gpu> { /* private */ }

impl<'gpu> Render<'gpu> {
    pub fn new(
        context: &'gpu GpuContext,
        scene: &Scene,
        target: &RenderTarget,
        nodes: &NodeLibrary,
    ) -> Result<Self>;
    pub fn pass_count(&self) -> NonZeroU32;
    pub fn render_pass(&mut self, cancel: &CancelToken) -> Result<PassStatus>;
    pub fn read_pass(&self) -> Result<Vec<[f32; 4]>>;
    pub fn read_image(&self) -> Result<RenderedImage>;
    pub fn warnings(&self) -> &[Warning];
}

#[non_exhaustive]
pub enum PassStatus { Added { samples: u32 }, Finished, Cancelled }

#[derive(Clone, Default)]
pub struct CancelToken { /* Arc<AtomicBool> */ }
impl CancelToken {
    pub fn new() -> Self;
    pub fn cancel(&self);
    pub fn is_cancelled(&self) -> bool;
}

#[non_exhaustive]
pub enum Warning {
    IgnoredExposure { image: Arc<str>, exposure: f32 },
    NegativeDomeValues { count: u64 },
    InvalidSamples { count: u64 },
    NoLight,
}
```

`Warning` reports a problem that does not stop the render, and its `Display` text is what the tool prints. COR-49 gives the conditions of the first two, and COR-56 that of `InvalidSamples`.

`NoLight` means that the path tracer renders a scene that has no light and no visible instance with an emissive material, so the image is black. It is known before the first pass. A light with a brightness of 0 still counts as a light.

COR-20. A render has one pass buffer (PRP-7). Only the last dispatch of a pass writes to it and adds the samples to the sums, so until then it holds the last complete pass.

`render_pass` checks the token before each dispatch. A cancelled pass skips the last dispatch, so it changes nothing that a caller can read. The next call of `render_pass` renders the same sample again from its start.

`read_pass` returns the last complete pass. A pixel holds its RGB value and 1, or four zeros when its sample was invalid (COR-56). A render of channels only has no samples, so the call gives an `InvalidRenderTarget` error.

`read_image` returns the mean of all complete passes. Before the first complete pass, both methods return an error of the kind `NoCompletePass`.

COR-21. The first pass renders all channels of the debug kernel. Each channel has one dispatch, which writes the buffer that `read_image` reads, without accumulation. A view averages `samples` passes, with the ray at a random position in the pixel.

`pass_count` returns the number of passes of the finished image, which is `samples`, or 1 for a render of channels only. `Finished` means that these passes exist and that the call did no work.

`Render::new` loads the kernel, and every pass uses that module, so a later change in a node file has no effect on the render.

## 7. Debug Kernel

### 7.1. Channels

COR-22. One Rust enum `Channel` names the channels of this table. The last three are diagnostics of the path tracer, which come from its accumulated sums (COR-56 and COR-80).

For every other channel, `channel.slang` holds one function that returns the value at a `SurfacePoint`. As an AOV of the path tracer, such a channel is an extra dispatch of the debug kernel at the pixel centre. It therefore has one definition (PRP-3), and the shading of the path tracer does not write it.

| Channel | EXR channels | Type | Value without a hit |
| --- | --- | --- | --- |
| `depth` | `depth.Z` | `f32` | Positive infinity |
| `normal-geometric`, `normal-smooth`, `normal-shading`, `normal-tangent` | `<name>.X`, `.Y`, `.Z` | `f32` | 0 |
| `position`, `tangent` | `<name>.X`, `.Y`, `.Z` | `f32` | 0 |
| `uv`, `barycentrics` | `<name>.U`, `.V` | `f32` | 0 |
| `facing` | `facing.id` | `u32` | 0. Front is 1 and back is 2 |
| `material`, `object`, `instance` | `<name>.id` | `u32` | 0 |
| `primitive` | `primitive.id` | `u32` | 0. A hit has the source face plus 1 |
| `base-color`, `emission` | `<name>.R`, `.G`, `.B` | `f32` | 0 |
| `roughness`, `metallic`, `ior`, `opacity` | `<name>.V` | `f32` | 0 |
| `invalid` | `invalid.count` | `u32` | The number of invalid samples of the pixel, as with a hit |
| `samples` | `samples.count` | `u32` | The number of samples of the pixel, as with a hit |
| `variance` | `variance.Y` | `f32` | The estimated variance of the mean luminance of the pixel, as with a hit. It changes the samples of the image (COR-80) |

`depth` is the distance from the camera to the hit, in scene units. `normal-smooth` is the interpolated normal before COR-17 flips it. It is the geometric normal where the mesh has no normals or the interpolated normal has length 0. `normal-shading` is the result of COR-17, and `normal-tangent` is that normal in the frame of the surface, where only a normal map makes it differ from +Z.

`tangent` is the direction of increasing U, as a vector of length 1. It is 0 on a mesh without UVs and where the UVs of a triangle lie on a line. `barycentrics` holds the weights of the second and the third vertex of the triangle.

An identifier is the number from the scene model, and 0 means none, such as a surface with the default material. The colours of the material channels are linear Rec. 709 values and use the colour type `Rgb`. `base-color` is `base_weight` times `base_color`, with its texture, and `emission` is `emission_luminance` times `emission_color`.

The path tracer writes a channel only when `RenderTarget::aovs`, or the option `--aov`, names it. A diagnostic together with the debug kernel is an `InvalidRenderTarget` error.

COR-23. The debug kernel writes every channel as `[u32; 4]`, with the bits of a floating-point value unchanged, so one buffer type carries identifiers and measurements. Identifiers are never filtered, tone mapped, or converted to floating point (PRP-10).

### 7.2. Views

COR-24. `View` selects what the debug kernel shows, and each variant holds its own settings. `View::Channel` shows one channel. The others are RGB images for a person to look at, and they are black where a ray meets no surface:

- `Solid` lights the surface with three fixed directional studio lights that move with the camera. `SolidColoring` selects its colour, and the default is `Material`.
- `Wireframe` draws the triangle edges one pixel wide. Alone, the lines are white on black. Over the solid view, they are a dark shade of the surface colour. The default is over the solid view with its default colouring. It shows the triangulation, not the source faces. At a silhouette, only the half of the line that lies on the surface is visible.
- `Occlusion` traces rays from the surface over the hemisphere around the shading normal, weighted by the cosine, up to `distance` in scene units. A distance that is not finite and above zero is an `InvalidRenderTarget` error.

When `distance` is `None`, the default, it is a tenth of the diagonal of a box along the axes of the world. The box contains the transformed bounding box of the mesh of each visible instance, so it can be larger than the exact bounding box of the scene.

`Material`, `Object`, and `Random` give each surface a colour from its `MaterialId`, `ObjectId`, or `InstanceId`. The hue advances by the golden ratio from one identifier to the next, and the saturation and the brightness also vary, so neighbouring identifiers differ clearly. Identifiers that are far apart can get similar colours. Identifier 0 is light grey.

The steps of the hue, the saturation, and the brightness between identifiers, and the ranges of the last two, have one definition in Rust, which the shader receives.

`Texture` uses the value of the channel `base-color`. The default view is `Solid`.

Of the studio lights and the MatCap of PRP-9, `M1` has only the lights, because a MatCap needs an image texture.

### 7.3. Translating Materials on Demand

COR-25. The renderer translates materials only for a channel, view, or kernel that reads their parameters, and only those of visible instances. The channel `material` and the colouring `Material` read only the identifier. A scene with a material that `M1` cannot render therefore still shows its geometry.

`check_materials` translates the materials of all visible instances without a GPU. It applies the rules of COR-43 for the kernel that the caller names, whatever an image would show. It can therefore reject a scene whose geometry the debug kernel can still show.

## 8. Colour

### 8.1. Compile-Time Choice

COR-26. The colour type is fixed when Slang compiles a kernel, which is when the tool loads it. One binary of `soma` offers both colour builds, and the caller picks one with `ColorMode`. Its default is `Spectral` until the owner answers `COQ-3`. No GPU code branches on the choice.

`DEC-7` says that the choice is made at compile time. This design reads that as the compile time of Slang, with one binary, and the owner has not confirmed this reading (`COQ-6`).

A pair of Cargo features would exclude each other, which DEP-1 of `docs/rust-coding-standards.md` forbids. One binary also lets one test run compare the two builds.

```slang
public interface ISpectrum
{
    float at(float wavelength);
}

public interface INumbers
{
    static const int COUNT;
    static This constant(float number);
    float at(int index);
    [mutating] void set(int index, float number);
}

public interface IColor
{
    associatedtype Domain;
    associatedtype Indices : INumbers;
    static Domain sampleDomain(float random);
    static This constant(float value);
    static This evaluate(SpectrumRecord spectrum, Domain domain);
    static This evaluateReflectance<S : ISpectrum>(S spectrum, Domain domain);
    static This evaluateEmission<S : ISpectrum>(S spectrum, Domain domain);
    static Indices refractiveIndices(float index, float dispersion, Domain domain);
    static This ofIndices(Indices numbers);
    static float3 toWorkingRgb(This value, Domain domain);
    This plus(This other);
    This times(This other);
    This dividedBy(This other);
    This scaled(float factor);
    This saturated();
    This raisedTo(float exponent);
    This keepHero();
    float hero();
    float mean();
    float largest();
    static This load(RWStructuredBuffer<float4> buffer, uint slot);
    void store(RWStructuredBuffer<float4> buffer, uint slot);
}
```

For `Rgb`, `Domain` is empty, `keepHero` changes nothing, and `hero` returns the red component. For `Spectral<N>`, `Domain` holds the wavelengths of the path and the probability density of each. `saturated` limits each component or wavelength to the range 0 to 1. `load` and `store` read and write the colour of a slot in the buffers of COR-40. Kernels, BSDFs, lights, and textures use only this interface.

`Indices` holds one number for each index of refraction that a colour has. It is `Numbers<N>` for `Spectral<N>` and `Numbers<1>` for `Rgb`, and the type `Numbers` implements `INumbers`. `ofIndices` gives each component the number of its index, so the three components of `Rgb` are equal. TRN-20 describes the use of `Indices`, `refractiveIndices`, and `raisedTo`.

### 8.2. Working Space

COR-27. The working space is linear RGB in the space of `Rgb` in the scene model (SCN-9), whose white point is D65. Both builds accumulate the film in it. Values can be negative or above 1, because a spectrum can have a colour outside the gamut, and the film does not clamp them. The RGB build limits the colour that it computes from a colour temperature (COR-34) or from an `ISpectrum` (COR-35).

The rest of Section 8 describes the spectral build. Light, reflectance, transmittance, and the index of refraction are functions of wavelength from 360 nm to 830 nm, and a path samples them at wavelengths drawn at random from that continuous range.

### 8.3. Wavelength Sampling

COR-28. Each path draws one random number $\xi$ and derives $N$ wavelengths by rotating it through the range [WILKIE2014]. With $\lambda_a = 360$ nm and $\lambda_b = 830$ nm:

$$\lambda_j = \lambda_a + (\lambda_b - \lambda_a) \, \mathrm{frac}\left(\xi + \frac{j}{N}\right), \quad j = 0, \ldots, N - 1$$

Each wavelength has the density $p(\lambda_j) = 1 / (\lambda_b - \lambda_a)$, which the path carries with it. The first, $\lambda_0$, is the hero wavelength. A new path draws a new $\xi$, so the image converges to the integral over the whole range, for every $N$.

$N$ changes the noise and the cost, not the expected image. `WavelengthCount` accepts 1 to 8, and the default is 4. Any other number is an `InvalidRenderTarget` error.

A density that follows the sensitivity of the eye would lower the noise, and it can replace the uniform one inside `sampleDomain`. The rotation is then applied to $\xi$, before the function that maps $\xi$ to a wavelength. COR-29 stays correct in that order only, because the rotated numbers are uniform and the rotated wavelengths would not have the new density.

### 8.4. Combining the Wavelengths

COR-29. The wavelengths of a path are combined by MIS with the balance heuristic. Let $f(x, \lambda)$ be the contribution of the path $x$ at the wavelength $\lambda$, and let $p(x \mid \lambda)$ be the density with which the sampler would generate $x$ if $\lambda$ were the hero wavelength. With the colour matching function $\bar{c}$ of one component of the film, the estimate is:

$$\hat{I} = \frac{\sum_{j=0}^{N-1} f(x, \lambda_j) \, \bar{c}(\lambda_j) / p(\lambda_j)}{\sum_{k=0}^{N-1} p(x \mid \lambda_k)}$$

When the sampling density does not depend on the wavelength, this is the plain average over the $N$ wavelengths.

A path stores two colour values that follow from this formula. The throughput $\beta_j$ is the product of the scattering terms at $\lambda_j$, divided by the density for the hero wavelength. The ratio $r_k$ is the density for $\lambda_k$ divided by the density for the hero wavelength, so $r_0 = 1$. With glass, a common factor scales both (TRN-22). A contribution of the emission $L_j$ is then $\beta_j L_j / \mathrm{mean}(r)$, and Section 9.5 extends the denominator with light sampling.

COR-30. `toWorkingRgb` applies the film. It averages the radiance of each wavelength times $\bar{x}$, $\bar{y}$, and $\bar{z}$ over its density $p(\lambda_j)$, and multiplies the result by a constant matrix from XYZ to the working space. The matrix takes its white point from D65 with the same colour matching functions and the same integral as the film, and not from published coordinates, so D65 gives exactly (1, 1, 1).

The colour matching functions are the multi-lobe fits of Wyman et al. [WYMAN2013]. The kernel can evaluate them at any wavelength without a table. The tables of the CIE have a share-alike licence, CC BY-SA 4.0, which does not suit the dual licensing of `DEC-1`.

### 8.5. Dispersion

COR-31. At a refraction whose index depends on the wavelength, each wavelength of a smooth surface leaves in its own direction. The path follows the direction of the hero wavelength. The densities of that direction for the other wavelengths are zero, so `keepHero` sets their $\beta_j$ and $r_k$ to zero.

The formula of COR-29 then needs no special case: $\mathrm{mean}(r)$ becomes $1/N$, which scales the hero wavelength by $N$. Setting $\beta_j$ to zero without $r_k$ would darken the image by that factor.

`M1` has this mechanism, and a dielectric in the tests uses it. Section 6 of `docs/design/transmission.md` applies it to the glass of OpenPBR and covers rough surfaces and reflections.

### 8.6. Sources of Spectra

COR-32. `ISpectrum` has these implementations:

| Type | Definition |
| --- | --- |
| `SigmoidSpectrum` | The smooth reflectance of Jakob and Hanika [JAKOB2019], given by three coefficients |
| `BlackbodySpectrum` | Planck's law at a temperature, divided by its value at 830 nm |
| `DaylightSpectrum` | The illuminant D65, a `TabulatedSpectrum` (COR-73) |
| `TabulatedSpectrum` | Samples at a fixed spacing, interpolated linearly, and zero outside their range. A shader that evaluates a table with fewer than two samples does not compile |

`SpectrumRecord` holds one spectrum from the scene in two `[f32; 4]` elements. The first holds the three coefficients and a scale. The second holds the RGB value and the illuminant, which is 0 for none, -1 for D65, and otherwise a temperature in kelvin. The RGB build reads the RGB value, and the spectral build reads the rest.

A reflectance has no illuminant and the scale 1, and an emission has D65 or a temperature. For a temperature, the scale includes the normalization of the blackbody, and the RGB value includes its colour (COR-34).

COR-73. The D65 table is `d65_table` of Mitsuba 3 [MITSUBA3], with 95 samples from 360 nm to 830 nm in steps of 5 nm, interpolated linearly. The lookup clamps its index to the last interval, because rounding can give a wavelength of exactly 830 nm. The licence of the table is in the style of BSD-3-Clause, which `DEC-21` allows. The source tree carries the copyright notice and the licence text of Mitsuba 3 beside the table.

The table is normalized to the power at 560 nm, so the import checks its scale. A test compares every sample with `CIE_Illum_D6500` of pbrt-v4 [PBRT4], and the chromaticity of the table with that of D65.

One risk remains. Mitsuba 3 and pbrt-v4 name the CIE or nothing as the origin of their tables, and the CIE offers its own files under CC BY-SA 4.0 [CIE-D65]. Bare facts are generally not protected by copyright, but the database right of the European Union is unsettled for such tables, so a proprietary release needs legal advice first.

Nothing is copied from the files of the CIE. The fallback is to compute D65 from the daylight formula of the CIE, whose component values raise the same question of origin.

COR-33. The method of Jakob and Hanika converts RGB to a spectrum. It finds a sigmoid of a quadratic polynomial in wavelength that lies between 0 and 1 everywhere, and that has the given RGB value under D65. Their reference code is under BSD-3-Clause [RGB2SPEC], so a port is allowed under `DEC-21`, with its notice kept.

The fit uses the colour matching functions and the matrix of COR-30 and the D65 table of COR-73. It does not use the tables in the reference code, because a fit to other functions than those of the film would not return the given RGB value.

The variable of the polynomial is the wavelength scaled to the range 0 to 1, and the coefficient of the square comes first:

$$x = (a \, t + b) \, t + c, \quad t = \frac{\lambda - \lambda_a}{\lambda_b - \lambda_a}, \quad R(\lambda) = \frac{1}{2} + \frac{x}{2 \sqrt{1 + x^2}}$$

The scaled variable keeps the evaluation in `f32` accurate. `SigmoidSpectrum` in the kernel has to use the same variable and the same order of $a$, $b$, and $c$, or the coefficients give a different spectrum. It clamps the result to the range 0 to 1, because rounding in `f32` can leave that range.

`render::spectrum` computes the coefficients on the CPU when a scene is uploaded for the path tracer. A colour with a component outside the range 0 to 1 has no such spectrum, and COR-43 rejects it.

Equal components give a constant reflectance. Reflectances of exactly 0 and 1 have no finite constant coefficient, so the magnitude of that coefficient is limited to $10^6$, at which the evaluation in `f32` gives 0 and 1.

The coefficients of a colour that is not grey are limited to a magnitude of 500, because a steeper curve can match the given colour at the integration points but not in the integral itself. The fit starts from the constant curve of a grey and can keep it, so a colour whose mean is within about $10^{-6}$ of 0 or 1 can exceed the limit.

With this limit the fit does not reach some saturated colours close to black, such as (0.005, 0, 0.001), and their complements close to white. Each component of a fitted reflectance differs from the given one by at most 0.001.

COR-34. An emission of the colour $c$ with the largest component $c_{\max}$ becomes $2 c_{\max} \, R(\lambda) \, D(\lambda)$, where $R$ is the reflectance fitted to $c / (2 c_{\max})$ and $D$ is D65, normalized as in COR-30. An emission with a colour temperature uses the blackbody spectrum in place of $D$, scaled to the luminance of (1, 1, 1). The RGB build multiplies the colour by the RGB value of that spectrum, with negative components set to zero.

When $c_{\max}$ is 0, the emission is black, and the renderer stores a scale of 0 without a division. An emission colour is an `InvalidValue` error when a component is negative or not a number, or when $2 c_{\max}$ is not finite in `f32`. A temperature gives the same error when its blackbody has no visible light to normalize, as at 0 K or below. So does an emission whose scale or RGB value is not finite in `f32` after the multiplication with the blackbody.

In `M1`, only an image can carry an RGB emission with a negative component. That component is clamped at 0 before the conversion (COR-49), which changes the light of such an image.

The schema of UsdLux recommends that a spectral renderer computes the RGB value of the blackbody and converts it to a spectrum. The spectral build deviates from this and uses the blackbody spectrum itself, for which the scene model keeps the temperature (SCN-21). A converted RGB value has the right colour but not the spectrum of a hot body, so surfaces lit by it would have other colours.

The scale of the blackbody follows the code of UsdLux, which normalizes the luminance. The text of the UsdLux schema says that 6500 K gives pure white, but neither that code nor this design gives it.

COR-35. A kernel has no conversion from RGB to a spectrum, because the fit runs on the CPU. A node of `M1` therefore mixes the colours that it receives, or brings its own `ISpectrum`. `M2` needs a conversion on the GPU for its image textures, through a table of coefficients in a buffer.

A node calls `evaluateReflectance` for what a surface does to light, and `evaluateEmission` for light. The RGB build needs the distinction, because it integrates a reflectance under D65 and a light without an illuminant. A reflectance of 1 at every wavelength and an emission of `DaylightSpectrum` then both give (1, 1, 1). In the spectral build, both methods return the value of the spectrum at each wavelength of the path.

In the RGB build, each call evaluates the spectrum at the 95 wavelengths of the D65 table (COR-73) and adds the values with constant weights. The sum treats the spectrum as linear between these wavelengths, so it can miss a feature narrower than 5 nm.

The RGB build limits each component of a reflectance to the range 0 to 1. Without the limit, a saturated reflectance that never exceeds 1 at any wavelength could have a component above 1, and the surface would add light. An emission has its negative components set to 0, as in COR-34. The spectral build limits neither.

The scene model has no spectra as input, so in `M1` a tabulated reflectance comes only from a node file or a test.

## 9. Path Tracer

### 9.1. Stages

COR-36. The stages are functions over Slang interfaces, and the schedule calls them (PRP-13):

```slang
public interface ICamera { Ray generate(float2 filmPosition); }
public interface ITracer
{
    Hit closest(Ray ray);
    Hit closestAfterLeaving(Ray ray);
    bool isOccludedAfterLeaving(Ray ray);
}
public interface IBsdf<C : IColor>
{
    C evaluate(float3 incoming);
    C pdf(float3 incoming);
    BsdfSample<C> sample(float4 random);
}
public struct SurfaceInputs<C : IColor>
{
    C baseColor;
    C specularColor;
    C transmissionTint;
    C.Indices interiorIndices;
    float metalness;
    float specularWeight;
    float roughness;
    float ior;
    float transmissionWeight;
    bool isFront;
}
public interface ISurfaceBsdf<C : IColor> : IBsdf<C>
{
    static This fromSurface(SurfaceInputs<C> surface, SpecularAlbedo albedo, float3 outgoing);
}
public struct BsdfSample<C : IColor>
{
    float3 incoming;
    C value;
    C pdf;
    bool isDelta;
    bool isDispersive;
}
public struct LightSample
{
    float3 incoming;
    float distance;
    float pdf;
    bool isDelta;
}
public interface ILightSampler<C : IColor>
{
    uint choose(float3 position, inout uint random);
    float choicePdf(uint light, float3 position);
    LightSample sample(uint light, float3 position, uint4 random);
    float pdf(uint light, float3 position, float3 direction);
    C emission(uint light, float3 direction, C.Domain domain);
}
```

`PinholeCamera`, `RayQueryTracer`, `UniformLights`, and `OpenPbrBsdf` implement these interfaces. The debug kernel calls the functions `cameraRay` of `camera.slang` and `closestHit` of `tracer.slang` directly.

The path tracing kernel builds the BSDF of a surface with `fromSurface` of the link-time type `SceneBsdf` (COR-7). The BSDF receives the outgoing direction only there, so the values that it computes from that direction and stores hold for every later call.

The two methods of `ITracer` whose names end in `AfterLeaving` are for rays that start on a surface, and they check each hit as COR-55 requires.

The directions of `IBsdf` are in the frame of the shading normal, which is the +Z axis there. `IBsdf.pdf` returns one density for each wavelength, as COR-29 needs. `evaluate` includes the cosine at the surface. A rejected BSDF sample has the density zero. The path ends there without a division by that density, and the sample does not count as invalid.

`choose` selects a light and replaces `random` with a number that `sample` can use (COR-46). `choicePdf` returns the probability of that selection. `sample` then samples a point or a direction on the light, and `pdf` returns the density of that second step alone, in solid angle. For a distant light and a dome light, `distance` is the largest finite `f32`.

`emission` returns the radiance that arrives from a direction, and does not test whether the light covers that direction. For a light of a single direction, `isDelta` is set, `emission` returns the irradiance instead, and the density of the sample is 1. After sampling a light, `shade` calls `emission` only for a direction into which the surface can scatter light, so it evaluates no dome image for the others. These directions are above the surface, and for glass also below it (TRN-7).

Every sampler of `M1` has an exact density, so the interfaces have no state for "no exact pdf" (PRP-15). The change that adds the first estimator without an exact density adds that state.

COR-37. `ITracer` uses ray queries in a compute shader (PRP-14). They need no payload size, shader table, or recursion limit, which `slango` does not check against the shader. A test compares their hits with a ray caster on the CPU (Section 14).

Tracing stays a stage of its own, so a ray tracing pipeline can replace it when `M5` needs shader execution reordering.

### 9.2. Schedule

COR-38. A pass runs these compute shaders. It starts with `reset` and `generate`, and the sequence `reset`, `intersect`, `shade`, and `shadow` then repeats for each surface interaction, up to `max_depth`:

| Shader | Work |
| --- | --- |
| `reset` | Sets the counters of the queues that the next shaders fill to zero |
| `generate` | Draws the wavelengths, sets the initial values of each path, and fills the path queue |
| `intersect` | Traces the ray, and adds the emission of the nearest surface and of each light that the ray meets before it. Moves the hit away from the edges of its triangle and writes it with its position and offset (COR-55) |
| `shade` | Chooses one light and samples it, applies Russian roulette, samples the BSDF, and fills the shadow queue and the next path queue |
| `shadow` | Traces the shadow rays and adds the light that arrives |
| `accumulate` | Converts the radiance to the working space, checks it, and adds it to the film |

One more `intersect` follows the last depth, so that the last ray can reach a light or an emitting surface, and `accumulate` ends the pass. Because `intersect` adds both kinds of emission at every depth, an emissive mesh and a light of the same shape give the same image at every `max_depth`. A pass has $4D + 4$ dispatches for a depth of $D$, without those of the channels.

At depth 0, `intersect` computes the camera ray from the random numbers of the pixel, so no buffer holds the limits of that ray (COR-18).

COR-39. A queue is a buffer of slot indices with an atomic counter. `slango` has no indirect dispatch, so each shader is dispatched at the size of the film, and a thread whose index is not below the counter returns at once. The CPU does not know how many paths are live, so it always runs every depth.

The dispatch has two dimensions, because a film in one dimension could need more than the 65,535 thread groups that Vulkan guarantees. The shaders that read a queue number their threads group by group, so live paths share thread groups.

The order of the entries in a queue varies between runs, and the image does not, because each slot writes only its own data and a random number depends only on its indices.

COR-40. `PathData` holds these buffers. The buffers of the colour type, written $C$, use one element for up to four wavelengths and two for more:

| Buffer | Element | Contents |
| --- | --- | --- |
| `origin`, `direction` | `[f32; 4]` | The ray, and after `intersect` the position of the hit in place of its origin. The fourth components hold the number $\xi$ of COR-28 and the offset $\delta$ of COR-55 |
| `hit` | `[u32; 4]` | Instance index, triangle, and barycentrics as bits |
| `throughput`, `ratio`, `lightRatio`, `radiance` | $C$ | $\beta$, $r$, the ratio $s$ of COR-46, and the sum so far |
| `shadowOrigin`, `shadowDirection` | `[f32; 4]` | The shadow ray and its length |
| `shadowLight` | $C$ | What to add when the light is visible |
| `pathQueue`, `nextPathQueue`, `shadowQueue` | `u32` | The queues. The first two are exchanged at each depth |
| `counters` | `u32` | The lengths of the three queues |
| `medium` | `u32` | The current medium (TRN-15) |

`Film` holds the results of the path tracer and of the views of the debug kernel:

| Buffer | Element | Contents |
| --- | --- | --- |
| `pass` | `[f32; 4]` | The pass buffer of COR-20 |
| `sums` | `[f32; 4]` | The sum of the samples, and the number of samples |
| `compensations` | `[f32; 4]` | The compensation of each sum (COR-19), and the number of invalid samples |
| `sequenceSums` | `[f32; 4]` | The sum of the luminance for each of the four sequences of COR-80 |
| `sequenceCompensations` | `[f32; 4]` | The compensation of each value in `sequenceSums` |
| `invalidSamples` | `u32` | The number of invalid samples of the whole render, in one element |

Without `medium` and the two buffers of the sequences, the buffers of the two structures take 220 bytes for each pixel with up to four wavelengths, or 300 bytes with more. A scene with glass adds the bytes of `medium` (TRN-20). The buffers of the sequences add 32 bytes when the image has the channel `variance`, and have only one element each otherwise. Each channel of COR-23 adds 16 bytes.

A large film can therefore exceed the memory of the GPU before the scene does. Rendering by `region` needs less memory.

COR-41. The surface data of the first hit is available through the debug channels, and the `shadow` shader is the only place that adds sampled light. A shading stage that receives the total light at a point (PRP-28) can be inserted after `shadow`, with a buffer in place of the direct addition to `radiance`. `M1` has no such stage.

### 9.3. Random Numbers

COR-42. Random numbers come from Sobol sequences with hash-based Owen scrambling, the method of Burley [BURLEY2020]. They cover the range of each choice more evenly than independent numbers, which lowers the noise.

The numbers come in sets of four `u32` values, one for each dimension of a Sobol sequence. A function without state computes a set from the pixel index, the sample index, the number of the set, and the seed. A pixel therefore gives the same result for any region, order, or cancellation. All 32 bits of the sample index take part, so a render can continue past the number of samples that was planned.

The shader computes a set in these steps:

1. The hash `pcg4d` [JARZYNSKI2020] of the pixel index, the number of the set, the seed, and a fourth value gives five seeds, in two calls. The fourth value tells the two calls apart and includes the sequence number of COR-80.
2. The operation `seeds ^= seeds >> 16` mixes the upper bits of each seed into the lower ones.
3. Owen scrambling with the first seed turns the sample index into the index of a point, which shuffles the order of the points.
4. For each dimension, the direction numbers of the bits that are set in that index are combined with exclusive or.
5. Owen scrambling with one of the other four seeds changes the result of each dimension.

Step 2 is a precaution, because the finished numbers have no known correlation without it. The lowest output bits of `pcg4d` correlate between neighbouring pixels, sets, and seeds, and the step removes this correlation. The lowest bit of a seed alone decides whether the scrambling flips the highest bit of a number.

Step 4 is an unrolled loop over the 32 bits of the index. The direction numbers are constants in the shader, so the sequences need no buffer.

A floating-point number uses the upper 24 bits of a value, so it is always below 1.

The direction numbers and the hash of the scrambling are ported from Cycles [CYCLES] under Apache-2.0, which `DEC-21` allows. The file `crates/soma-render/slang/soma/cycles.LICENSE`, beside `random.slang`, holds the notices of Cycles, the licence text, and a statement of what the port changed.

COR-78. Numbers of one set are spread evenly together. Each set has seeds of its own, so nothing spreads the numbers of different sets evenly together. Choices that depend strongly on each other therefore share a set. In this table, $d$ is the depth:

| Set | Number of the set | First value | Second value | Third value | Fourth value |
| --- | --- | --- | --- | --- | --- |
| Camera, in both kernels | 0 | Horizontal film position | Vertical film position | $\xi$ of COR-28 | Unused |
| Occlusion view, in the debug kernel | 1 | Direction | Direction | Unused | Unused |
| BSDF | $1 + 3d$ | Direction | Direction | Choice of the lobe (COR-75) | Side of the surface, for glass only (TRN-10) |
| Light | $2 + 3d$ | Choice of the light, and then the first number of the point on it (COR-46) | Second number of the point | Horizontal position in the texel of a dome, and the side of the surface at glass (TRN-17) | Vertical position in the texel of a dome |
| Russian roulette | $3 + 3d$ | Survival | Unused | Unused | Unused |

The occlusion view uses the set that the BSDF has at depth 0, because both kernels use one list of sets.

For a dome with an image, the first number of the point selects the row of the texel and the second selects the column (COR-53).

The first two values of a set are the best distributed. Among the first $2^m$ points that a pixel takes from a sequence, exactly one falls into each elementary interval of area $2^{-m}$ of these two dimensions, which does not hold for every pair of dimensions. The two numbers of a position or a direction therefore come first.

A film position is uniform within the pixel, which is a box filter.

COR-79. With ideal Owen scrambling, each point is uniform [OWEN2020]. When the sets are also independent, the estimate is unbiased for every number of samples. A hash with a 32-bit seed cannot produce every scramble [VEGDAHL2021], so this proof does not cover the method of COR-42. The tests of Section 14 check the uniformity of the numbers, the correlation between sets, and the mean of the image instead.

The number of samples does not have to be a power of two, but the error with another number can be larger than that of a smaller power of two [OWEN2020]. The sequence keeps its first point, with the sample index 0, because leaving it out can raise the error [OWEN2020].

The design leaves out three alternatives. A scramble that decides each bit separately needs a hash for each bit of each dimension, while the method of COR-42 scrambles all bits of a value at once. A table of finished points would take a buffer and end at its last point.

An order of the points that turns the error between pixels into blue noise needs the final number of samples in advance, as `ZSobolSampler` of pbrt-v4 does [PBRT4]. An image that stops early or continues would lose that property.

### 9.4. Material

COR-43. The renderer translates these node definitions into one OpenPBR parameter record:

| Definition | Translation |
| --- | --- |
| `ND_open_pbr_surface_surfaceshader` | The inputs of the next table |
| `UsdPreviewSurface` | `diffuseColor`, `metallic`, `roughness`, `ior`, `emissiveColor`, and `opacity` map to the OpenPBR input with the same meaning, with the defaults of UsdPreviewSurface |
| `ND_checkerboard_color3` | The built-in texture of Section 10, only as the input of a base colour |

| OpenPBR input | Use in `M1` |
| --- | --- |
| `base_weight`, `base_color`, `base_metalness` | Diffuse and metal lobes |
| `specular_weight`, `specular_color`, `specular_roughness`, `specular_ior` | Specular lobe and metal edge colour |
| `emission_luminance`, `emission_color` | Emission of the surface, in the unit of the lights |
| `geometry_opacity` | The debug channel only |

Section 3 of `docs/design/transmission.md` adds the inputs of glass to this table, to the table of ignored inputs, and to the values that give an `InvalidValue` error.

The squares of the checkerboard have the integer coordinates $\lfloor t_x x - o_x \rfloor$ and $\lfloor t_y y - o_y \rfloor$ for the UV coordinates $(x, y)$, the input `uvtiling` $(t_x, t_y)$, and the input `uvoffset` $(o_x, o_y)$. A square has `color2` when the sum of its coordinates is even, and `color1` when it is odd.

The renderer ignores an input that cannot have an effect, even when it is connected to another node, because an authoring tool can write such an input for a lobe that is off. A condition in this table holds when the input has exactly that value, as a constant or by default. It also holds when the value has the wrong type, so the renderer reports that input once and not the inputs that depend on it:

| Definition | Condition | Ignored inputs |
| --- | --- | --- |
| OpenPBR | `coat_weight` is 0 | `coat_color`, `coat_roughness`, `coat_roughness_anisotropy`, `coat_ior`, `coat_darkening`, `geometry_coat_normal`, `geometry_coat_tangent` |
| OpenPBR | `fuzz_weight` is 0 | `fuzz_color`, `fuzz_roughness` |
| OpenPBR | `thin_film_weight` is 0 | `thin_film_thickness`, `thin_film_ior` |
| OpenPBR | `transmission_weight` is 0, or `base_metalness` is 1 | `transmission_color`, `transmission_depth`, `transmission_scatter`, `transmission_scatter_anisotropy`, `transmission_dispersion_scale`, `transmission_dispersion_abbe_number` |
| OpenPBR | `subsurface_weight` is 0, or `base_metalness` is 1 | `subsurface_color`, `subsurface_radius`, `subsurface_radius_scale`, `subsurface_scatter_anisotropy` |
| OpenPBR | `base_metalness` is 1, or both `transmission_weight` and `subsurface_weight` are 0 | `geometry_thin_walled` |
| OpenPBR | `base_metalness` is 1 | `transmission_weight`, `subsurface_weight`, `base_diffuse_roughness` |
| OpenPBR | `base_weight` is 0 | `base_color`, `base_diffuse_roughness` |
| OpenPBR | `specular_weight` is 0 | `specular_color` |
| OpenPBR | `specular_roughness` is 0 | `specular_roughness_anisotropy`, `geometry_tangent` |
| OpenPBR | `specular_roughness_anisotropy` is 0 | `geometry_tangent` |
| OpenPBR | `emission_luminance` is 0 | `emission_color` |
| `UsdPreviewSurface` | `clearcoat` is 0 | `clearcoatRoughness` |
| `UsdPreviewSurface` | `useSpecularWorkflow` is 0 | `specularColor` |
| `UsdPreviewSurface` | `opacity` is 1 | `opacityMode`, `opacityThreshold` |
| `UsdPreviewSurface` | Always | `occlusion`, `displacement` |

In OpenPBR, `geometry_thin_walled` also makes an opaque surface double-sided. That has no effect here, because the renderer shades both sides of every surface (COR-17).

`occlusion` is for renderers that do not trace the light between surfaces, and `displacement` affects only an output that the reader ignores (SCN-37).

Any other definition gives an `UnsupportedMaterial` error. So does a connection to an output that the definition does not support, from an input or from the surface of the material. The supported output is `surface` for `UsdPreviewSurface` and `out` for the other two definitions.

Each of these inputs gives the same error, unless the table of ignored inputs names it:

- An input that the renderer does not support, with a value that differs from its default.
- An input other than a base colour that is connected to another node.
- An input whose value has the wrong type.
- An input that the definition does not have.

The error lists the first 100 problems, each with its material, its node, and the input or output concerned, and gives the number of the others. A quoted name is cut after 1,024 bytes. Without these limits, a scene could fill the memory with one error.

Without the error, an ignored input that has an effect would give a wrong image without a message. The path tracer also returns the error for an opacity or an index of refraction below 1, from either surface definition.

The path tracer returns an `InvalidValue` error that names the material and the input for these values, unless the table of ignored inputs names the input:

- A `base_weight`, or a component of a reflectance colour, outside the range 0 to 1. The reflectance colours are `base_color`, `specular_color`, `diffuseColor`, and both colours of the checkerboard.
- A `base_metalness`, `specular_roughness`, `metallic`, or `roughness` outside the range 0 to 1.
- A negative `specular_weight`.
- An `emission_luminance` that is negative or above half of the largest finite `f32`.
- An emission colour that COR-34 rejects.
- A product of `emission_luminance` and the largest component of the emission colour above the same limit, because COR-34 doubles it. For this product, the error names the emission of the material instead of an input.

A surface that reflects more light than it receives adds light at every reflection, so the image has no meaning. A metalness outside its range would give a part of the BSDF a negative share. The rules are the same in both colour builds, so a scene does not render in one and fail in the other. A material that also has unsupported parts gives the `UnsupportedMaterial` error first.

The debug kernel accepts all these values and shows them, because its channels are where a user looks for such a mistake.

`MaterialOverride::Default` replaces every material, so a user can still render the shapes and the lights of such a scene.

The default material, for a slot with `None`, is OpenPBR with the default of every input.

COR-44. The lobes are written in Slang over `IColor`, from the OpenPBR specification. PRP-17 proposes this instead of Adobe's `openpbr-bsdf`. The code of Adobe uses one three-component vector type for colours and directions and addresses three channels by number, so it cannot carry $N$ wavelengths without a fork.

The model has these parts:

- The specular lobe is a GGX microfacet reflection, sampled from the distribution of visible normals. The Fresnel term is that of a dielectric, or the metal model of OpenPBR.
- The diffuse lobe scales a Lambertian lobe by the light that the specular lobe does not reflect, as COR-74 defines.
- The compensation lobe of a metal returns the light that its specular lobe loses.
- `sample` and `pdf` use the three lobes and the probabilities of COR-75. A microfacet direction below the surface is a rejected sample (COR-36).
- The microfacet width is the square of the roughness and at least $10^{-3}$, so no lobe of `M1` is a perfect mirror.
- `specular_weight` acts on the dielectric and the metal as COR-76 defines.

The specular lobe describes light that the microfacets reflect once. On a rough surface, some light meets a second microfacet, and the lobe loses it. Without the compensation lobe, a rough metal would be too dark and its colour too weak. In a dielectric, the diffuse lobe receives this light (COR-74).

The compensation follows Kulla and Conty [KULLA2017], one of the methods that the OpenPBR specification names. With the metalness $B$, the cosines $\mu_o$ and $\mu_i$, and the albedo $E$ and the denominator $I$ of COR-74 at $t = 1$, the lobe is, including the cosine at the surface:

$$B \, F_{ms} \, \frac{(1 - E(\mu_o)) \, (1 - E(\mu_i)) \, \mu_i}{\pi \, I}, \quad I = 2 \int_0^1 (1 - E(\mu)) \, \mu \, d\mu, \quad F_{ms} = \frac{\bar{F}^2 \, (1 - I)}{1 - \bar{F} \, I}$$

$\bar{F}$ is the mean of the metal Fresnel term over the hemisphere, weighted by the cosine. In this mean, the Schlick term $(1 - \mu)^5$ becomes $1 / 21$, and the edge term $\mu (1 - \mu)^6$ becomes $1 / 126$. The factor `specular_weight` and the limits 0 and 1 of COR-76 then apply to $\bar{F}$. $F_{ms}$ is the share of the lost light that leaves the surface after further reflections.

These are approximations of the material model, not of light transport. The scaling of the diffuse lobe replaces the layering of OpenPBR, and the compensation lobe replaces the exact paths of light between microfacets. Coat, fuzz, thin film, subsurface scattering, anisotropy, and diffuse roughness come later, and `docs/design/transmission.md` specifies transmission.

COR-76. For the dielectric lobe, `specular_weight` $w_s$ changes the index of refraction $\eta$ to $\eta'$, as in OpenPBR 1.1.2. $F_s$ is the reflectance at normal incidence before that change:

$$F_s = \left(\frac{1 - \eta}{1 + \eta}\right)^2, \quad \varepsilon = \mathrm{sgn}(\eta - 1) \sqrt{w_s F_s}, \quad \eta' = \frac{1 + \varepsilon}{1 - \varepsilon}$$

The shader limits $\varepsilon$ to at most 1. This has the same effect as a limit of $1 / F_s$ for the weight, and needs no division when $F_s$ is 0. At this limit $\eta'$ is infinite, and the Fresnel term is its limit, 1.

The shader computes the Fresnel term from $\varepsilon$ and $1 / \eta'$, in a form that is exactly 0 at $\varepsilon = 0$. A dielectric with a `specular_weight` of 0 is therefore an exact Lambertian surface.

For a metal, `specular_weight` multiplies the whole Fresnel term, and the product is clamped to the range 0 to 1 for each wavelength. The upper limit keeps a metal with a weight above 1 from reflecting more light than arrives. The lower limit is needed because the metal model of OpenPBR becomes negative for a black metal with a black `specular_color`.

COR-74. Let $E(\mu)$ be the directional albedo of the dielectric specular lobe, which is the fraction of light that the lobe reflects for a direction with the cosine $\mu$. With the diffuse albedo $\rho$ and the cosines $\mu_o$ and $\mu_i$ of the outgoing and incoming directions, the diffuse lobe is:

$$f_d = \frac{\rho}{\pi} \, \frac{(1 - E(\mu_o)) \, (1 - E(\mu_i))}{2 \int_0^1 (1 - E(\mu)) \, \mu \, d\mu}$$

The lobe is reciprocal, and with $\rho = 1$ the diffuse and specular lobes together reflect all light. A scaling by the Fresnel term of a smooth surface alone would darken rough white objects at grazing angles, because it ignores the light that the rough lobe loses there. The denominator is above zero in every entry of its table, because the lower bound of the microfacet width keeps $E$ below 1 at grazing angles.

$E$ is taken without `specular_color`. It depends on $\mu$, the roughness, and the index $\eta'$ of COR-76, in the form $t = (\eta' - 1) / (\eta' + 1)$. For an index of 1 or more, $t$ is the $\varepsilon$ of COR-76, so the shader does not compute it from $\eta'$.

The table has 64 entries in $\sqrt{\mu}$, 64 in the roughness, and 32 in $t^{1/4}$, each evenly spaced from 0 to 1. The square root puts more entries at grazing angles, where $E$ changes fastest. The fourth root puts more entries just above an index of 1, where the Fresnel term at grazing angles jumps and even spacing in $t$ fails. The entries at $\mu = 0$ hold the limit for small $\mu$, and those at $t = 1$ hold the albedo of the lobe with a Fresnel term of 1, which the metal uses.

The shader interpolates linearly along the three axes. A second table holds the integral in the denominator, computed from the interpolated $E$ and interpolated along the other two axes, so the diffuse lobe matches the first table exactly. The white albedo then differs from 1 only by the interpolation error of $E$. That error stays within the tolerance of COR-69 for $\mu$ of at least 0.01 and an index $\eta'$ from 1.15 to 3.

Below that range of the index the error can exceed the tolerance, and above it the error grows as $t$ approaches 1. A `specular_weight` below 1 brings $\eta'$ closer to 1 and can reach the low indices, and a weight well above 1 can reach the high ones. `M1` accepts this limit, and `COQ-8` asks for another spacing.

The tables are the same for every process and slow to compute, so the crate ships them as data. The first one takes 512 KiB in memory. Its entries at $t = 0$ are all zero, so the file leaves them out and the loader adds them.

In the first table $\mu$ changes fastest, then the roughness, then $t$, and the second has the same order without $\mu$. Each file starts with the number of entries of the table along each axis, as `u32`, and then holds its values, as `f32`, all in little-endian order. The number for $t$ includes the entries that the first file leaves out.

`just update-specular-albedo` generates both, and the tables that TRN-11 adds for glass, by numerical integration, with the same bound on the microfacet width as the kernel (COR-2). For $E$ it integrates over the visible normals of the lobe, through uniform samples of a spherical cap [DUPUY2023].

In the stretched space of the GGX lobe, the directions reflected at these normals are distributed uniformly on the cap $z \ge -h$, where $h$ is the height of the stretched outgoing direction. The normal is the half vector of the outgoing direction and the reflected one.

The generator uses only addition, subtraction, multiplication, division, and square roots, whose results IEEE 754 defines exactly. The files are therefore the same on every machine, and the test that recomputes a sample of the entries compares every bit.

COR-75. `sample` picks one of three lobes with a probability proportional to its weight. In the table, $B$ is `base_metalness`, $\kappa_j$ is `specular_color`, and $\rho_j$ is the diffuse albedo. $E_d$ is the albedo of COR-74 for the dielectric, and $E_m$ is the one at $t = 1$. $R_{m,j}$ is the metal Fresnel term after `specular_weight` and the clamp of COR-76, and $F_{ms,j}$ is the factor of COR-44. The means are over the wavelengths $\lambda_j$ of the path, or over the components in the RGB build.

| Lobe | Weight | Density |
| --- | --- | --- |
| Specular | $(1 - B) \, \mathrm{mean}_j(\kappa_j) \, E_d(\mu_o) + B \, \max(\mathrm{mean}_j(R_{m,j}(\mu_o)), 0.01) \, E_m(\mu_o)$. The second term is 0 when `specular_weight` is 0 | That of the visible normals, for the dielectric and the metal together |
| Diffuse | $(1 - B) \, \mathrm{mean}_j(\rho_j) \, (1 - E_d(\mu_o))$ | $\mu_i / \pi$ |
| Compensation | $B \, \mathrm{mean}_j(F_{ms,j}) \, (1 - E_m(\mu_o))$ | The one below |

Each weight is divided by the sum of the three. The density of the material is the sum of the densities of the three lobes, each multiplied by its probability. When the sum of the weights is zero, the density is zero and the sample is rejected.

The density is the same for all wavelengths. In the RGB build, a density for each component would bias the image, because the estimate of COR-29 needs each component to be the hero equally often, and the hero of `Rgb` is always red.

With the microfacet width $\alpha$ and $b = (2 \alpha)^2$, the density of the compensation lobe and the cosine of a sample for the random number $u$ are:

$$p(\mu_i) = \frac{\mu_i}{\pi \, (\mu_i^2 + b) \, \ln(1 + 1 / b)}, \quad \mu_i^2 = b \left(\left(1 + \frac{1}{b}\right)^u - 1\right)$$

The light that a smooth metal loses lies near the horizon. With the density $\mu_i / \pi$, samples there would be rare and have a large weight.

The metal Fresnel term at $\mu_o$ is only an estimate of the share that the specular lobe reflects. Its error affects the noise and not the expected image.

The lower bound of 0.01 keeps the term of the metal above zero when its Fresnel term at $\mu_o$ is 0. A lobe that can reflect at any angle needs a selection probability above zero, because otherwise light that only BSDF sampling finds is lost.

### 9.5. Lights and Combined Weights

COR-45. The renderer supports the light shapes of the scene model:

| Shape | Sampling | Size factor for `Normalization::BySize` |
| --- | --- | --- |
| Sphere | Uniform over the cone of directions that the sphere covers | The world-space area |
| Rectangle | Uniform over the area, converted to solid angle | The world-space area |
| Distant | Uniform over a cone with half the angle of the light | See below |
| Dome | Section 9.6 | 1 |

For a distant light with the half angle $\theta$, UsdLux gives the factor $\pi \sin^2 \theta$ up to $\pi / 2$, and $\pi (2 - \sin^2 \theta)$ above it [USDLUX]. A distant light of angle 0 has the factor 1, and its emission is the irradiance on a surface that faces it. Only light sampling reaches such a light. A distant light shines along $M (0, 0, -1)$, where $M$ is the linear part of its transform.

A sphere light whose transform makes it an ellipsoid gives an `UnsupportedLight` error. The squared lengths of the transformed axes can differ from their mean by at most $10^{-4}$ of that mean, and the same limit holds for the dot product of two axes. A rotation written with four decimals is within the limit.

A sphere light emits outward only. For a point inside it, `sample` returns the density zero, and a ray that starts there collects nothing from it.

A rectangle emits on the side to which $M^{-T} (0, 0, -1)$ points. This is the side of the local -Z axis under a mirrored transform too, for the reason in COR-16. For a point behind the rectangle or in its plane, `sample` returns the density zero. The world-space area is $|M_x \times M_y| \, w \, h$ for the first two columns of $M$, the width $w$, and the height $h$.

Lights are visible to every ray, and they neither block nor scatter light. A ray passes through a sphere or a rectangle in front of the nearest surface and collects its emission on the side that emits. Shadow rays ignore the shapes for the same reason, so both techniques of COR-46 estimate the same image.

`intersect` tests every light for each ray, so the cost grows with the number of lights, and more than 1,024 lights give `SceneTooLarge`. `M5` covers many lights.

A light whose size, position, or emission does not fit in `f32` gives an `InvalidValue` error that names the light. The same error occurs when twice the largest value of a dome image, or its product with the emission of the light, is not finite in `f32`.

`check_lights` finds the errors of the lights without a GPU, and returns the warnings of COR-49. It has no camera, and the positions on the GPU are relative to the camera (COR-15), so only `Render::new` finds a light that is too far from it.

COR-46. `shade` calls `choose`, which selects one light uniformly, and then `sample` for that light. At glass it does so from both sides of the surface (TRN-17). `choose` reads the first value of the light set (COR-78) as a fraction of $2^{32}$ and multiplies it by the number of lights. The integer part of the product is the index of the light. The calculation is exact and needs no 64-bit integers, which a device may not support in shaders.

`choose` replaces the value with the fractional part of the product, again as a fraction of $2^{32}$, and `sample` uses it as the first number of the point. Each light covers an interval of the first value, so the points on each light are spread evenly too, and one set is enough for both choices. With the limit of COR-45, the fractional part takes at least $2^{22}$ different values for each light.

The density $p_l$ is the product of `choicePdf` and `pdf` for the light. The balance heuristic combines light sampling with BSDF sampling and with the wavelengths of COR-29. A light sample in the direction $\omega$ adds this, where $\beta$ and $r$ are the values before the scattering, $f_j$ includes the cosine, and $p_k$ is the density of the BSDF for $\lambda_k$:

$$\frac{\beta_j \, f_j(\omega) \, L_j / p_l(\omega)}{\mathrm{mean}_k \left( r_k \, (p_l(\omega) + p_k(\omega)) / p_l(\omega) \right)}$$

For a sample with `isDelta`, no BSDF sample can find the light, so the term has no $p_k$. With the probability $P_c$ of `choicePdf` and the irradiance $H_j$, it is:

$$\frac{\beta_j \, f_j(\omega) \, H_j}{P_c \, \mathrm{mean}_k (r_k)}$$

When the density of a light sample is zero, `shade` adds nothing. This covers a point inside a sphere light, and a rectangle seen from behind or edge-on. It is not an invalid sample.

After a BSDF sample, the path stores $s_k = r_k / p_0(\omega)$ and updates $\beta$ and $r$. When the ray then meets a light, it adds this with the updated values:

$$\frac{\beta_j \, L_j}{\mathrm{mean}_k \left( r_k + s_k \, p_l(\omega) \right)}$$

The value $s$ is zero for camera rays and after a delta event of the BSDF. An emissive mesh is not in the list of lights, so only BSDF samples find it, with $p_l = 0$. The result is unbiased and noisy for small emissive meshes.

COR-47. Russian roulette starts at the fourth interaction. A path survives with the probability $q = \min(0.95, \max_j \beta_j / \mathrm{mean}(r))$, and its $\beta$ is divided by $q$. The probability is the same for every wavelength of the path, so $r$ does not change.

### 9.6. Dome Light

COR-48. The owner decided that `M1` has a dome light (`DEC-24`), and the details here are a proposal. The dome light is `LightShape::Dome` of the scene model, whose image convention SCN-73 states.

For a direction $d$ in the local space of the light, the position in the image, with $v = 0$ at the top row, is:

$$u = \frac{1}{2} - \frac{\mathrm{atan2}(d_x, d_z)}{2 \pi}, \quad v = \frac{\mathrm{atan2}\left(\sqrt{d_x^2 + d_z^2}, d_y\right)}{\pi}$$

The arc cosine of $d_y$ is the same angle, but near the poles its rounding error in `f32` can exceed the height of a texel. At a pole, where $d_x$ and $d_z$ are both 0, the shader uses the longitude 0, because `atan2(0, 0)` is undefined in SPIR-V.

The linear part of the transform of a dome with an image has to be a rotation or a reflection with a uniform scale, within the limit of COR-45. Any other transform gives `UnsupportedLight`, because it would change the solid angle of each pixel. The renderer makes the axes perpendicular in `f64` before the upload, because the limit accepts axes that are slightly off.

A dome without an image emits one colour in every direction, so it can have any transform. The renderer treats it as a distant light of 360 degrees, but keeps the size factor 1 of a dome.

The reader includes the up axis of the stage in the transform, so it needs no code here.

COR-49. The renderer reads the image from the bytes of `Image`, as OpenEXR or Radiance HDR, which it recognizes by the first bytes. A Radiance file starts with `#?RADIANCE` or `#?RGBE`. A file of another format, a file that cannot be decoded, and a file that breaks a rule below give an `InvalidImage` error. These rules apply to both formats:

- An image has at least one pixel and at most 16,384 by 8,192. The renderer checks the size in the header before it decodes any pixel.
- The values are linear Rec. 709. When the file declares primaries and a white point, each coordinate is within 0.001 of that of Rec. 709.
- Every value is finite, because the image otherwise has no usable integral. The error gives the number of invalid pixels and the position of the first.

Of an OpenEXR file, the renderer reads the first part that has the channels `R`, `G`, and `B` and no deep data, at its largest level. These rules apply to the file:

- Every part keeps the limit on the size, no block takes more than 2 GiB when decoded, and the file is long enough for the number of blocks that its parts declare. These checks also come before the decoding.
- Each block that it reads belongs to that part and level, and no two blocks have the same place.
- The data window equals the display window, because the image covers the whole sphere.
- The image is not a cube map.

A line of a Radiance file holds whole pixels. In an image at least 8 pixels wide, it can instead hold each component on its own. These rules apply to the lines:

- A line with separate components states its length, which matches the width of the image.
- In a line of whole pixels, at most two markers that repeat the previous pixel follow each other.
- No run of pixels is empty in a line with separate components, and no run goes beyond the end of its line.

A negative value becomes 0, because filtering often leaves small negative values in such images. `NegativeDomeValues` counts these values in all images, up to three for each pixel. An image that is black everywhere gives a light without emission.

Like the image reader of OpenUSD, the renderer does not apply the `EXPOSURE` of a Radiance file. `IgnoredExposure` names the image and gives the product of its `EXPOSURE` lines when that is not 1. It does not apply `COLORCORR` either, and gives no warning for it.

COR-50. `slango` 1.0.0 has no floating-point textures, so `domeTexels` is a storage buffer with one `[f32; 4]` for each pixel, and the shader filters it bilinearly. The filter wraps horizontally and clamps at the top and bottom. Only `light.slang` reads the buffer, so a float texture can replace it later.

A scene can have several domes, and images that share their bytes are stored once. An image takes about 20 bytes for each pixel, of which its distribution takes 4, so the largest allowed image needs about 2.5 GiB. The images of all domes together can have at most 268,435,455 pixels, because one buffer holds the texels of all of them (COR-14). More give `SceneTooLarge`.

COR-51. In the RGB build a texel holds its RGB value. In the spectral build it holds the three coefficients and the scale $2 c_{\max}$ of COR-34, without the illuminant. The shader evaluates the spectrum of each of the four texels and then filters the results, because an interpolated coefficient gives a different colour. The emission of the light supplies the illuminant, so the light at $\lambda$ is the product of the filtered result and the illuminant.

Fitting each pixel would be slow, so the renderer first builds a table of coefficients, once for each process, and interpolates linearly in it. The largest component of $c / (2 c_{\max})$ is always $1/2$, so the table covers three faces of a cube, one for each component that can be the largest, with 33 by 33 entries for each face. Only dome images use it. The interpolation changes each component of a pixel by at most 0.01 of the largest component of that pixel.

COR-52. The dome is sampled by texel, and then uniformly in solid angle inside the texel. The weight of a texel is the integral of the bilinearly filtered luminance over its area in the image, times its solid angle. This integral is a fixed blend of the 3 by 3 texels centred on it.

Bilinear filtering spreads a bright texel into its neighbours. A weight from the texel alone would give a black neighbour the probability zero although it emits, so light sampling would miss that light. With the blend, a texel has weight zero only when the filtered image is zero across the whole texel.

The density is constant in a texel and the radiance is not. This adds noise but no bias, because the estimate divides the filtered radiance by the density that `sample` used. A column interval $\Delta\phi$ and the polar angles $\theta_1$ and $\theta_2$ of a row give the solid angle and the density:

$$\Omega = 2 \, \Delta\phi \, \sin\frac{\theta_1 + \theta_2}{2} \, \sin\frac{\theta_2 - \theta_1}{2}, \quad p(\omega) = \frac{P(\mathrm{row}) \, P(\mathrm{column} \mid \mathrm{row})}{\Omega}$$

To sample the polar angle, the shader draws $\zeta$ uniformly between $\sin^2(\theta_1 / 2)$ and $\sin^2(\theta_2 / 2)$ and sets $d_y = 1 - 2 \zeta$ and $\sin\theta = 2 \sqrt{\zeta (1 - \zeta)}$. This is uniform in solid angle. Both formulas avoid a difference of two cosines, which loses its digits near the poles.

At the lower pole, $1 - \zeta$ loses all its digits. The shader therefore counts the rows from the nearer pole and changes the sign of $d_y$ in the lower half of the image.

COR-53. The probabilities are stored as cumulative sums of `u32` integers with the total $2^{31}$. Each image has one array for its rows and one for the columns of each row. `sample` searches them with a random integer, and `pdf` takes the difference of two neighbouring entries. Both use the same integers, so rounding of the probabilities cannot make them disagree (PRP-15).

A texel with a positive weight has at least one unit. `sample` returns the density of the texel that it selected. A sampled direction within the rounding error of an edge can fall into the next texel, for which `pdf` returns another density.

With the formulas of COR-48 and COR-52, this error is a small fraction of a texel in the local space of the light, also at the poles. The rotation to the world and back adds an error of its own. In the rows beside a pole of the largest image, it can move a direction by about one column.

COR-54. A small, bright sun in the image is found by light sampling with the right probability, so diffuse and rough surfaces converge. Paths that reach the sun only after several reflections stay noisy. The renderer does not clamp such samples, because clamping adds bias.

A file in 16-bit floating point cannot hold more than 65,504, so the sun of such a file can be darker than the real one, and the renderer cannot detect it.

### 9.7. Numerical Care

COR-55. The position of a hit is interpolated from the points of the triangle, because the error of a position computed from the length of the ray grows with the distance. A shadow ray to a sphere or a rectangle ends $10^{-4}$ of its length before the light. `intersect` uses the same margin for a light that a path meets, so both techniques of COR-46 agree on which surfaces hide a light.

Rounding can make a ray hit the surface that it starts from. Every ray that leaves a surface, such as a shadow ray, a ray after a BSDF sample, or a ray of the occlusion view, therefore needs both an offset of its origin and a check of its hit. A camera ray needs neither, because it does not start on a surface.

The offset covers the triangle that the ray leaves. The check covers a neighbour in the same plane, whose error depends on its own size and can exceed the offset when it is much larger.

The method follows the self-intersection avoidance of the NVIDIA OptiX Toolkit [OPTIX-TOOLKIT], but the bound and the code are the project's own. The toolkit assumes a limit for the error of the transforms and has no term for the rounding of the ray direction. The bound here measures the error of the reported transform at each hit and has such a term.

The bound uses these symbols. A tilde marks the absolute value of each component of a vector or a matrix, and "world" means the space of COR-15:

- $u = 2^{-24}$: The largest relative error of one rounding in `f32`.
- $v_0$, $e_1$, $e_2$: The first point and the two edges of the triangle in object space.
- $E$: The extent of the triangle in object space, a vector that holds for each axis the largest absolute component of $e_1$, $e_2$, and $e_1 - e_2$.
- $R$: The largest component of $E$.
- $n$, $n_w$: The computed geometric normal in object space and in the world, each of length 1.
- $p$, $x$: The computed position of the hit in object space and in the world.
- $A$: The linear part of the transform from object to world.
- $B$, $b$: The linear part and the translation of the transform from world to object that the driver reports for the hit.
- $s = n^T B n_w$: The change of the height above the plane of the triangle, in object space, for each unit of length along $n_w$.
- $g^T = n^T B - s \, n_w^T$: The part of $n^T B$ that is not along $n_w$.
- $\delta$: The offset, as a length in the world.

The new origin is $x + \delta n_w$ for a ray that leaves on the front, and $x - \delta n_w$ on the back. The traversal transforms the ray to object space, where an origin $o$ has the height $n^T (B o + b - v_0)$ above the plane of the triangle.

The offset changes this height by $\delta s$. The ray cannot hit the triangle when $\delta s$ is at least the sum of the errors of the height:

| Error | Source | Bound |
| --- | --- | --- |
| $\varepsilon_1$ | Rounding of $x$, and the error of the reported transform as an inverse | $\lvert n^T (B x + b - p) \rvert$, computed for each hit |
| $\varepsilon_2$ | Computing $\varepsilon_1$ ($8u$ for $B x + b$, $4u$ for $p$), the transform of the origin in the traversal ($4u$), and rounding of the new origin ($u$) | $13 u \, (\tilde{n}^T \tilde{B} \tilde{x} + \tilde{n}^T \tilde{b}) + 4 u \, \tilde{n}^T \tilde{p}$ |
| $\varepsilon_3$ | The direction of the ray | $(\tilde{g}^T + 8 u \, \tilde{n}^T \tilde{B}) \, \tilde{A} E$ |
| $\varepsilon_4$ | The tilt of the computed normal against the triangle | $\lvert n^T e_1 \rvert + \lvert n^T e_2 \rvert$ |
| $\varepsilon_5$ | Interpolating $p$ ($4u$ for the edges, $2u$ for $v_0$), computing $\varepsilon_4$ ($8u$), and the triangle test of the traversal ($8u$) | $20 u R \, (\tilde{n}_x + \tilde{n}_y + \tilde{n}_z) + 2 u \, \tilde{n}^T \tilde{v}_0$ |

Each factor of $u$ counts the roundings that a value goes through. Computing $\varepsilon_1$ subtracts $p$ from $B x + b$ and takes the dot product with $n$, which is one subtraction, one multiplication, and two additions, so the factor of $p$ is 4. A product in $B x + b$ goes through one multiplication and three additions before these four, so its factor is 8. The transform of the origin in the traversal has only the first four.

The position $p$ is computed as $(v_0 + \beta_1 e_1) + \beta_2 e_2$ with the barycentric weights $\beta_1$ and $\beta_2$. The point $v_0$ goes through the two additions. An edge also has the rounding of its own subtraction and that of the multiplication by its weight, which makes four. In $\varepsilon_4$, each of the two edges has its own subtraction, one multiplication, and two additions, which makes eight.

The bound $\varepsilon_3$ follows from the change of the height along a direction $d$, which is $n^T B d = s \, n_w^T d + g^T d$ for each unit of length. For a ray that leaves on the front, $n_w^T d$ is not negative, so only $g^T d$ and rounding can lower the ray.

Within the extent of the triangle, the ray moves by at most $E$ on the axes of object space, and so by at most $\tilde{A} E$ on those of the world. The back is symmetric.

The offset is the sum of the errors divided by a lower bound of $s$, and the first factor covers the rounding of this formula itself:

$$\delta = (1 + 32 u) \, \frac{\varepsilon_1 + \varepsilon_2 + \varepsilon_3 + \varepsilon_4 + \varepsilon_5}{s - 8 u \, \tilde{n}^T \tilde{B} \tilde{n}_w}$$

$\delta$ is 0 when the denominator is not positive or the result is not finite. This includes a triangle whose computed normal is zero (COR-16).

In the path tracer, `intersect` computes $\delta$ and stores it for `shade` (COR-40). The formula needs the transform that the ray query reports, and storing one value for each path takes less memory than storing the transform.

`intersect` also moves a hit that is close to an edge of its triangle into the triangle, because the offset alone does not keep a path inside a closed room. Beside the edge where two walls meet, the new origin can lie behind the other wall. It can also lie so close in front of that wall that the check of hits rejects the real hit. In both cases the ray leaves the room, and light from outside enters it.

For each vertex $k$, let $l_k$ be the length of the opposite edge, and let $a$ be the area of the triangle, both in the world. The shader raises each barycentric weight to at least this value and then divides the three weights by their sum:

$$\min\left(\frac{4 \delta \, l_k}{2 a}, \frac{1}{3}\right)$$

The hit then lies about four offsets or more from each edge, and it stays in the plane of the triangle. In a triangle that is too small for this distance, it moves towards the centroid. The shader computes the stored $\delta$ for the moved hit. The occlusion view does not move its hits.

Light can still leak in two places:

- In a sharp wedge between two walls. At the distance $d$ from the edge, the new origin has the height $d \sin\theta - \delta \cos\theta$ above the other wall for the angle $\theta$ between the walls, which is small or negative when $\theta$ is small.
- Where two separate meshes intersect, because the line of intersection is not an edge of either mesh.

The check of a hit uses the values of the triangle that the ray hits. With the height $h = n^T (B o + b - v_0)$ of the origin $o$ and its change $v = n^T B d$ along the direction $d$ of the ray, the bounds $\varepsilon_h$ and $\varepsilon_v$ of their errors are:

$$\varepsilon_h = \lvert n^T e_1 \rvert + \lvert n^T e_2 \rvert + 8 u \, (\tilde{n}^T \tilde{B} \tilde{o} + \tilde{n}^T \tilde{b}) + 4 u \, \tilde{n}^T (\tilde{v}_0 + \tilde{e}_1 + \tilde{e}_2), \quad \varepsilon_v = 8 u \, \tilde{n}^T \tilde{B} \tilde{d}$$

The hit counts only when the ray starts on one side of the plane and moves towards it, both by more than the errors, which means $h > \varepsilon_h$ and $v < -\varepsilon_v$, or $h < -\varepsilon_h$ and $v > \varepsilon_v$.

A hit on a triangle whose computed normal is zero never counts, because its area is zero up to rounding, and the ray can start on it without an offset. A point whose shading normal is zero counts as open in the occlusion view, and a path ends there, because no direction is defined for its rays.

When the check rejects a hit, the search goes through the hits in the order of distance, and it continues from the next `f32` after the distance of each one that the check rejects. After eight rejected hits in that order, the ray counts as one without a hit.

The bound relies on two properties of the driver that this design takes from no specification. The transform that the driver reports is the one that its traversal uses, and the traversal rounds no more than the table says. The $8u$ of the triangle test covers the constant of the OptiX Toolkit and the triangle test of lavapipe in Mesa 25.0.7, which computes the edge functions in double precision [MESA-LAVAPIPE]. `COQ-11` asks about single precision.

Where a driver breaks either property, a ray can hit the surface that it leaves.

The offset $\delta$ has to stay below the limit $2^{-17} L$, or else a ray can start behind a second surface that is farther from the first than this limit, and miss it. $L$ is the larger of two lengths. One is the largest distance of a point of the mesh from the origin of its object, times the largest scale of the instance. The other is the largest distance of a point of the mesh from the camera.

For a triangle whose width is the fraction $r$ of its length, the limit rises by $4 u L / r$, because the computed normal of a narrow triangle is less exact.

A scattered direction that lies on different sides of the shading and the geometric normal has the value zero. The solid angle of a small cone is computed as $4 \pi \sin^2(\theta / 2)$, because $1 - \cos\theta$ loses its digits.

COR-56. `accumulate` replaces an invalid sample with zero and counts it (PRP-11). A sample is invalid when a component is not finite or has a magnitude above $10^{30}$. The sum of $2^{24}$ samples (COR-19) within this limit stays finite in `f32`.

The shader compares the bits of the magnitude with those of the limit, because the driver of NVIDIA was observed to remove tests of the bit pattern for an infinity or a NaN from this kernel. It keeps `isfinite` and comparisons with a limit.

The image stays usable, but the lost samples bias it. Every render counts its invalid samples and gives a `Warning` with their number, whether or not the caller asks for the channel `invalid` of COR-22.

`accumulate` also counts the samples and the invalid samples of each pixel, for the channels `samples` and `invalid`. The counts use the fourth components of `sums` and `compensations` (COR-40), so they need no memory of their own.

COR-80. The samples of one Sobol sequence are not independent. The formula for independent samples divides the sample variance by the number of samples. It overstates the variance of the mean wherever the sequence lowers the noise.

With the channel `variance`, each pixel therefore uses four sequences (`DEC-29`), which have seeds of their own (COR-42). The sample with the index $i$ takes the point $\lfloor i / 4 \rfloor$ of the sequence $i \bmod 4$. Without the channel, sample $i$ takes the point $i$ of sequence 0.

`accumulate` adds the luminance of each sample to the sum of its sequence, with the compensation of COR-19. An invalid sample counts as zero there too. Let $n$ be the number of samples, $n_q$ the number and $m_q$ the mean luminance of those in sequence $q$, and $K = \min(n, 4)$ the number of sequences that have a sample. The channel is:

$$V = \frac{1}{K - 1} \sum_{q=0}^{K-1} \frac{n_q}{n} \, (m_q - m)^2, \quad m = \sum_{q=0}^{K-1} \frac{n_q}{n} \, m_q$$

`read_image` computes $V$ in `f64` on the CPU. It is positive infinity for one sample, or when it is too large for `f32`.

When each of the $K$ sequences has the same number of samples, $V$ is the sample variance of the $K$ means divided by $K$. This estimate is unbiased when the sequences are independent and their points uniform (COR-79). The counts are equal for two to four samples and for every multiple of four. For any other number, the counts differ by one, and $V$ is only approximately unbiased. The formula is exact there for independent samples, and the difference between the counts matters less as they grow.

The image has the extra noise of `DEC-29` because four short sequences cover the pixel less evenly than one long sequence. The estimate of one pixel is rough, because four means give only three degrees of freedom.

Splitting one sequence into two halves would keep the image unchanged. The halves depend on each other, however, and the difference between them overstates the variance.

### 9.8. Bias

COR-57. This table lists every choice of the path tracer that changes the expected image:

| Choice | Effect |
| --- | --- |
| `max_depth`, 8 by default | Light from longer paths is missing |
| Ray offsets, the check of hits, and shortened shadow rays | Light can leak or be lost between surfaces that are closer than the limit of COR-55, and light can leak after eight rejected hits, through a triangle whose computed normal is zero, or in the two places that COR-55 names |
| Moving hits away from edges (COR-55) | The light is computed for a slightly different point of the same triangle |
| Shading normals | Light is lost where the shading and geometric normals disagree |
| Replacing invalid samples | Light is lost, and the count is reported |
| `f32` sums | Rounding, within the bound of COR-19 for any number of samples |
| Finite precision of the random numbers | Directions come from a finite set |
| The limit for glass with an index close to 1 (TRN-8) | Below it, the light passes as through a smooth surface. Above it, glass with a roughness of 0 blurs its reflections slightly, and a wavelength whose index is still too close to 1 gets a larger one |
| Densities of glass that round to 0 | A few samples at grazing angles are lost (TRN-7) |
| Delta events of glass, and one current medium for each path | With an index close to 1, light from a distant light of angle 0 is missing (TRN-17). Absorption is wrong in the situations that TRN-15 lists |
| Densities at the edges of dome texels | Within the rounding error of an edge, `sample` and `pdf` can use different texels (COR-53), so the MIS weights there do not add up to 1 |

Apart from these effects, the wavelengths, light sampling, MIS, and Russian roulette add no bias, on the condition that the points are uniform and the sets independent (COR-79). The fitted spectra, colour matching functions, and lobes of COR-44 define the model that is rendered.

## 10. User Nodes

COR-58. A texture in `M1` is a Slang type that implements this interface:

```slang
public struct TextureInputs
{
    public SpectrumRecord color1;
    public SpectrumRecord color2;
    public float2 tiling;
    public float2 offset;
}

public interface ITexture
{
    static C evaluate<C : IColor>(TextureInputs inputs, SurfacePoint point, C.Domain domain);
}
```

This illustration shows a complete node file:

```slang
import soma.texture;

public struct Stripes : ITexture
{
    public static C evaluate<C : IColor>(TextureInputs inputs, SurfacePoint point, C.Domain domain)
    {
        float position = point.uv.x * inputs.tiling.x - inputs.offset.x;
        bool first = frac(position) < 0.5;
        if (first)
            return C.evaluate(inputs.color1, domain);
        return C.evaluate(inputs.color2, domain);
    }
}
```

The interface is generic over the colour type, so one node file can work in both colour builds. A file that asserts that `C` is `Rgb` compiles in the RGB build only.

A node file imports the interface as `import soma.texture;`. This import also provides `IColor`, `ISpectrum`, and the spectra of COR-32, so a node file can bring its own spectrum (COR-35). COR-7 limits the names under which it can import other files of the user.

COR-59. The built-in `Checker` implements `ND_checkerboard_color3` of MaterialX, whose inputs fill `TextureInputs`, with the squares of COR-43. A connected `texcoord` input is unsupported, and the texture uses the UVs of the mesh.

```rust
pub struct NodeFile { /* private */ }
impl NodeFile {
    pub fn new(path: impl AsRef<Path>, type_name: impl Into<String>) -> Result<Self>;
}

pub struct NodeLibrary { /* private */ }
impl NodeLibrary {
    pub fn new() -> Self;
    pub fn replace(&mut self, definition: &str, file: NodeFile) -> Result<()>;
    pub fn check(&self, kernel: Kernel) -> Result<()>;
}
```

`replace` accepts only `ND_checkerboard_color3` in `M1`, and any other name is an `UnknownNode` error. A second file for the same node is a `NodeAlreadyReplaced` error.

A replacement receives the inputs of the original node. It applies to every material, because the link-time type is one for each kernel.

This answers `OPQ-3` for `M1` alone: a node library is one Slang file and a type name. New node names, inputs that a node declares itself, several textures in one scene, and a library of many files wait for `M2`, which can use dynamic dispatch when slang-rust offers it.

COR-60. `NodeFile::new` accepts a type name that is one identifier of ASCII letters, digits, and underscores and does not start with a digit. It resolves the path to an absolute one. It rejects a path without an absolute form, such as an empty path, and a path that is not UTF-8 or that contains a quotation mark, a backslash, or a control character. The type name and the path go into the generated source, so another value could add code to the wrapper or break it.

The file name needs the extension `.slang`, because Slang adds it to any other name and would open another file.

`NodeFile::new` also rejects the type names `SceneTexture`, the link-time type of the kernel, and `ITexture`, its interface, because a wrapper that exports either one as the texture crashes the process. An alias of `SceneTexture` has the same effect, and COR-61 finds it. The names `SceneColor` and `SceneBsdf` are also rejected, whatever the kernel, because the wrapper of the path tracing kernel exports types of those names (COR-7).

In the path tracer, the export of the wrapper was observed to win over an export of `SceneBsdf`, `SceneColor`, or `SceneTexture` in a node file.

The type name must also differ from every type of Slang and of the modules that a kernel loads, and from the shader parameters of the kernel, `inputs` and `outputs`. Otherwise a type named `Checker` in the node file would be ambiguous, or the kernel would use the built-in one without a message. COR-61 checks this, because the check needs the compiler.

Apart from the helpers that COR-7 names, no other public type or function of the node file may have the name of a type or function of the renderer, because Slang can then report an ambiguous name. One such name is `PathInputs`, the type of a block in the wrapper of the path tracing kernel. In a file without any visibility modifier, every declaration is public.

COR-61. `NodeLibrary::check` compiles with `slang-compiler`, on the CPU, so that an error names the user's file and not the wrapper. It always checks the debug kernel, because an image of the path tracer can have channels that the debug kernel fills (COR-22). It also checks the path tracing kernel when `kernel` selects it.

The check has these steps:

1. It reads the node file, and rejects one that is not UTF-8 or contains a zero byte.
2. It loads the wrapper of each of these kernels without the node file, and rejects a type name that is already in use (COR-60). This also loads the modules of the renderer before the node file, as COR-7 requires.
3. It compiles the node file in the same session. The error gives the text of Slang with its file, line, and column.
4. It rejects each shader parameter that the file or its imports declare, such as a global `uniform` value or a buffer, because the renderer sets none of them. The error gives their names. The step also rejects a specialization constant, even one with a default value. Functions and `static const` values are allowed.
5. It looks up the type through a small generated module that imports the node file as the wrapper does, so a private type of the same name in an import does no harm. It rejects a type that is missing, and one that stands for `SceneTexture`: as an alias, through an import, or with `SceneTexture` as a type argument. When the file also passes on another type of the same name with `__exported import`, the type counts as missing, and the message names this cause too.
6. It compiles another generated module, which exports the named type as `ITexture`. An error here, or in step 5 for a type that exists, means that the type is not public, has type parameters, or lacks the interface. Slang reports this only against the generated module, so the renderer writes its own message.
7. It compiles the debug kernel with the node, and then the path tracing kernel, if selected, for the colour build in its settings. An error in the path tracing kernel names the colour build.

Without a node file, `NodeLibrary::check` runs only step 7, with the built-in texture.

`Render::new` runs only a part of the check, as COR-8 specifies.

The check compiles with the settings that `slang-rhi` uses on Vulkan: SPIR-V without a profile, the macro `__VULKAN__` with the value `1`, the scalar layout, and row-major matrices. Code that depends on them is therefore checked as the device compiles it.

The check also assumes `spvRayQueryKHR`, the capability of the ray queries that COR-4 requires. `slang-rhi` passes every capability that the GPU reports to Slang, and the check does not know the others. It can therefore accept a file with a `__target_switch` on one of those that the device rejects, or reject one that the device accepts.

Slang loads a compiled module `name.slang-module` in place of `name.slang`, even when it is out of date, and gives no message. `slango` 1.0.0 has no option against this. In steps 3, 5, and 6, and whenever a context lists the files (COR-8), the renderer therefore asks Slang which modules it loaded, and rejects a compiled one with an error that names it. This covers the node file and every module that it imports, so a node file cannot use a library that exists only as a compiled module. At the same points, the renderer checks the names of the modules (COR-7).

A compile error in step 7, or in the load on the device, shows the errors in the node file and in the files that it imports. Slang returns diagnostics as text only, so the renderer keeps each error whose place is neither in the wrapper nor in a file of the renderer. When there is none, the error shows the whole text, and if that text reports an ambiguous name, it advises the user to rename the type or the function.

The text of an error in step 3 or 7, or in the load on the device, cuts each long line of Slang, except one that gives a place. `Error::shader_log` has the whole text.

A problem with the node file is an `InvalidNode` error, and so is a shader that does not compile with a node file. A shader that does not compile without one is a `Shader` error, which is a defect of the renderer. A failure to start the compiler, to load the modules of the renderer, or to list the files that Slang read has the same kind.

## 11. Image Output

COR-62. `RenderedImage` holds the image, the AOVs, and the metadata in host memory. `write_exr` writes one OpenEXR file with one part and lossless compression. The image is `R`, `G`, `B` as 32-bit floats, in linear Rec. 709, and an AOV uses the channel names of Section 7.1. The name before the full stop is its layer. Identifiers and counts are 32-bit unsigned integers. The data window is the rendered region, and the display window is the whole image.

A render whose view is a channel has no image, so its file holds only channels.

One part was chosen over one part for each layer, because all layers have the same size. The attribute `software` holds the name and the version of the renderer.

In a file with an image, the attribute `soma.samples` holds the number of complete passes as an integer. `soma.seed` holds the seed as text, because the integers of the format are signed and cannot hold every seed.

`soma.color` holds the colour build, `rgb` or `spectral`, and is always `rgb` for a view. The option `--color` accepts the same names, which `ColorMode::name` returns. `soma.wavelengths` holds the number of wavelengths as an integer, and only a spectral image has it.

`soma.kernel` names the kernel, `path` or `debug` (PRP-36). `soma.max-depth` holds `max_depth` as an integer, and only an image of the path tracer has it.

A file that holds only channels has none of the attributes whose names start with `soma.`.

COR-63. `write_png` writes an 8-bit preview of the rendered region and takes a `PreviewSource`, which says what to show:

```rust
#[non_exhaustive]
pub enum PreviewSource { Image(ImagerSettings), Channel(Channel) }

#[non_exhaustive]
#[derive(Default)]
pub struct ImagerSettings { pub exposure: f32 }

pub fn write_png(
    path: impl AsRef<Path>,
    image: &RenderedImage,
    source: PreviewSource,
) -> Result<()>;
```

For `Image`, it multiplies the values by $2^e$ for the exposure $e$, which is 0 by default, clamps them, and applies the sRGB transfer function. The exposure belongs to the preview alone, so a caller can change it without another render.

An exposure that is not finite is an `InvalidValue` error, and a source that the image does not hold is an `Output` error.

Two kinds of channels are shown as colours, with the transfer function:

- `base-color` and `emission` are shown like the image with the exposure 0.
- An identifier gets its colour of the solid view (COR-24), except 0, which is black. `facing` is shown in the same way.

The values of the other channels are mapped as follows and written without the transfer function:

- Normals and tangents map from -1 to 1 onto 0 to 1.
- Other values map from the smallest to the largest finite value onto 0 to 1, with one range for all components of a channel. Positive infinity is white.

The EXR file never contains mapped values.

COR-64. Both functions write to a temporary file in the directory of the target and rename it, so a failed call leaves an existing file as it was. When the path is a symbolic link, the target is the file that it names, and the link stays. A link to a file that does not exist is an error.

`check_output_path` finds a path that cannot be written before a render starts, and `soma render` calls it before it reads the scene. It removes its temporary file at once, because a process that is killed during the render would otherwise leave the file behind. A later write can still fail, for example on a full disk.

On Unix, the new file has the read, write, and execute permissions of the regular file that it replaces, but no setuid, setgid, or sticky bit. When its group differs from that of the old file, it gets no group permissions, because they would apply to other users. The call fails when it cannot set these permissions.

Until these permissions are set, only the user can read the temporary file. Access control lists are not copied, so a restriction that only such a list sets is lost.

A process that ends at once runs no destructors, so it would leave the directory of COR-6 and an unfinished output file behind. The library therefore keeps a list of its temporary files, and a caller that is about to end the process calls `remove_temporary_files`, which removes everything on the list. The function ignores failures, and a finished output file is not on the list.

The list closes when the removal starts, so that no other thread leaves a new file behind. Every later call that needs a temporary file fails, such as `GpuContext::new` or `write_exr`. The function waits for a file that another thread is creating, without a limit when a file system does not answer.

## 12. Command-Line Tool

### 12.1. Commands

COR-65. `soma` has three subcommands. These commands illustrate their use:

```sh
soma devices
soma check /tmp/scenes/room.usda --node ND_checkerboard_color3=/tmp/nodes/stripes.slang:Stripes
soma render /tmp/scenes/room.usda --output /tmp/room.exr --samples 256 --aov depth,normal-shading
soma render /tmp/scenes/room.usda --output /tmp/ids.exr --kernel debug --view instance --preview /tmp/ids.png
```

- `devices` prints one adapter name on each line of standard output, followed by ` (software renderer)` for an adapter of the kind `Software`. This mark is not part of the name, so `--adapter` does not accept it.
- `check` reads the scene, translates the materials of its visible instances and its lights, decodes the dome images, and compiles the kernels with the node file (COR-61), all for the kernel that `--kernel` selects. It needs no GPU and writes no image.
- `render` renders one image.

`check` prints one line for each part that passes and stops at the first part that fails, so a later part can hold another error. It also prints the warnings that `check_lights` returns. The line for the shaders names the colour build. With `--default-material`, it prints that it did not check the materials. With `--kernel debug`, it prints that it did not check the lights, which that kernel does not use. It never checks the cameras or whether a GPU accepts the shaders.

These options apply to `check` and `render`:

| Option | Default | Meaning |
| --- | --- | --- |
| `--time CODE` | The default time | The time code to read |
| `--lenient` | Off, which is strict | Use `Strictness::Lenient` in the reader. It does not affect errors of the renderer |
| `--asset-root DIR` | None | Another asset root. It can be repeated |
| `--node NAME=FILE:TYPE` | None | Replace a built-in node (COR-59). The name ends at the first `=`, and the type starts after the last `:` |
| `--default-material` | Off | Replace every material with the default one |
| `--kernel path\|debug` | `path` | The kernel |
| `--color rgb\|spectral` | `spectral` (COR-26) | The colour build of the path tracer |
| `--wavelengths N` | 4 | Wavelengths of a path in the spectral build |

These options apply to `render` only:

| Option | Default | Meaning |
| --- | --- | --- |
| `--output FILE` | Required | The EXR file |
| `--preview FILE` | None | An additional PNG file (COR-63). It shows the image of the path tracer, or what `--view` names |
| `--exposure STOPS` | 0 | Exposure of the preview |
| `--camera NAME` | The only camera | The prim path of a camera. It is required when the scene has several |
| `--resolution WxH` | `1280x720` | The size of the image |
| `--region X,Y,W,H` | The whole image | The part to render |
| `--view NAME` | `solid` | What the debug kernel shows: `solid`, `wireframe`, `occlusion`, or a channel that is not a diagnostic |
| `--solid-color NAME` | `material` | The colouring of the solid view, also behind a wireframe: `material`, `object`, `random`, or `texture` |
| `--wireframe-over solid\|none` | `solid` | Whether the wireframe lies over the solid view or stands alone |
| `--occlusion-distance X` | The default of COR-24 | The length of the rays of `occlusion`, in scene units |
| `--aov NAMES` | None | Channels of COR-22 to add, separated by commas |
| `--samples N` | 64 | Samples for each pixel |
| `--seed N` | 0 | Seed of the random numbers |
| `--max-depth N` | 8 | Surface interactions of a path (COR-19) |
| `--adapter TEXT` | The default adapter | Part of an adapter name |

`render` uses a software renderer only when `--adapter` is given. Without the option, it stops with an error when the default adapter is a software renderer, because a slow render would otherwise be the only sign that the driver of the GPU did not load.

When the scene has no camera with the name that `--camera` gives, or has several cameras and the option is absent, the error lists every camera of the scene.

Each of these is a usage error, because the tool would otherwise ignore an option silently:

- An option of another kernel or view, such as `--color` with `--kernel debug`, or `--view` without it.
- A diagnostic in `--aov` with `--kernel debug`.
- `--solid-color` with `--wireframe-over none`.
- `--samples`, `--seed`, or `--exposure` when `--view` names a channel.
- `--exposure` without `--preview`.
- `--wavelengths` with `--color rgb`.

A `--node` without a visible effect is not an error. When the output shows no texture, as with `--view depth` alone, the tool still checks the node file, but it does not say that the option has no effect.

It is also a usage error when `--output` and `--preview` name the same file, directly or through a symbolic link, because the preview would replace the image.

### 12.2. Output and Exit Status

COR-66. Results go to standard output, and progress, warnings, and errors go to standard error. On a terminal, one line shows the samples, the time, and the estimate of the time left. Otherwise a line appears at most every ten seconds, and none in the first ten.

An error prints its message, its sources, and each diagnostic with its file and position.

On Unix, `check` and `render` handle the signals `SIGINT`, which an interrupt from the keyboard sends, and `SIGTERM` in the same way:

- Once the passes have started, the first signal cancels the render. The tool writes the image of the complete passes and exits. When no pass is complete, it writes no image.
- A second signal, or one before the passes or during `check`, ends the process at once. The tool first calls `remove_temporary_files` (COR-64) and waits at most two seconds for it, so files stay behind when the removal takes longer.

When the tool ends the process at once, it skips the exit handlers, because the process was observed to crash in them with the driver of NVIDIA while another thread used the GPU.

When the tool cannot watch for a signal, as on every system other than Unix, it gives a warning and continues, and the signal keeps its default action.

The tool prints the warnings that are known before the first pass at once, and the others after the last pass. To `NoLight`, it adds a hint to use `--kernel debug`.

| Exit status | Meaning |
| --- | --- |
| 0 | Success, including a run with warnings |
| 1 | The scene, a material, a light, or a node file has an error, or the scene is too large (`SceneTooLarge`) |
| 2 | The command line is wrong or does not determine a camera of the scene, or its values give an `InvalidRenderTarget`, `UnknownNode`, or `NodeAlreadyReplaced` error or an `InvalidOptions` error of the reader |
| 3 | No suitable GPU, a software renderer without `--adapter`, not enough GPU memory, or a failure of the GPU |
| 4 | An output file, standard output, or the files of COR-6 (`TemporaryFiles`) cannot be written. When only the preview cannot be written, the error says that the image was written |
| 5 | A shader of the renderer does not compile (`Shader`), which is a defect of the renderer |
| 130 | Interrupted by `SIGINT` or `SIGTERM` |

## 13. Errors

COR-67. The renderer adds these kinds to `soma_render::ErrorKind`, beside those of SCN-30:

| `ErrorKind` | Condition |
| --- | --- |
| `NoGpu` | No adapter matches the name, or none was found, because the machine has none or its driver does not load |
| `GpuUnsupported` | The adapter lacks a feature that the renderer needs |
| `OutOfGpuMemory` | An allocation failed (COR-11) |
| `GpuFailure` | Any other failure of the GPU layer, such as a failed listing of the adapters, a listed adapter that does not open, a pipeline that the driver refuses, or a failed pass (COR-12) |
| `TemporaryFiles` | The files of COR-6 cannot be written, also after `remove_temporary_files` (COR-64), or the path of the temporary directory is not UTF-8 or contains a character that COR-60 rejects |
| `SceneTooLarge` | A limit of COR-11, COR-14, COR-45, or COR-50 |
| `InvalidRenderTarget` | An unknown camera, a field of view that is too wide (COR-18), an image or a region that COR-11 or COR-19 rejects, another setting outside its range, a diagnostic with the debug kernel, or `read_pass` on a render of channels only (COR-20) |
| `NoCompletePass` | An image is read before the first complete pass (COR-20) |
| `UnsupportedMaterial` | COR-43 |
| `UnsupportedLight` | COR-45 and COR-48 |
| `InvalidImage` | COR-49 |
| `UnknownNode`, `NodeAlreadyReplaced` | COR-59 |
| `InvalidNode` | COR-7, COR-8, COR-60, and COR-61 |
| `Shader` | COR-61 |
| `Output` | An image file cannot be written, or the image lacks what the preview shows (COR-63) |

The source of an error holds its text in a private type, so no type of `slango` becomes part of the API.

The text of an error and of its sources can quote a file of the user, and some characters change what a terminal shows. The text therefore escapes all control characters except newline and tab, the line and paragraph separators of Unicode, and the characters that change the direction of text.

When the code of a shader is the cause, `Error::shader_log` returns the whole text of the Slang compiler without escapes, so a caller escapes it before showing it in a terminal.

## 14. Tests

COR-68. A test that needs a GPU is in a module named `gpu`, whose tests have names that start with `gpu_`. The default profile of nextest leaves them out through its filter, and a profile named `gpu` selects them.

`just test-gpu` runs that profile on the owner's machine before each merge (`DEC-22`). It prints the name of the adapter, and it fails when no adapter exists or when the default one is a software renderer, so a missing driver does not look like success. The environment variable `SOMA_ALLOW_SOFTWARE_GPU`, unset by default, makes the tests accept a software renderer when its value is `1`.

`just update-golden-images` regenerates the golden images (COR-77). It needs a hardware GPU, whatever the value of that variable.

These layers run in CI, without a GPU:

| Layer | Oracle | What it catches |
| --- | --- | --- |
| Albedo tables | A sample of the entries, computed again (COR-74), and a separate integration of the lobe | Shipped data that no longer matches the generator, and a wrong generator |
| Spectra and film constants | Integration on a finer grid in independent code, and published CIE values | A fit that misses its RGB value, a wrong white point, and wrong colour matching functions |
| Materials, lights, and size factors | The formulas of UsdLux and the tables of COR-43 | A wrong default, unit, or mapping, and an input that has an effect and is ignored silently |
| Random numbers, in a port of the shader to Rust that is written for the tests | The primitive polynomials that define the direction numbers, the elementary intervals of a Sobol sequence, the uniform distribution of each point, and the zero correlation of independent seeds and numbers | A wrong direction number, a scramble that is not uniform or breaks the even spread, and seeds or numbers that correlate |
| Dome image | Small images made in the test | Wrong limits, pixels, or cumulative sums |
| Node files | Snapshots of the messages | An error that names the wrapper instead of the user's file |
| Compiling every kernel | Slang, for both colour builds, and the number of descriptor sets that Vulkan guarantees | A kernel that compiles with one colour type only, or that needs too many sets (COR-7) |
| Image files | Reading back what was written | Wrong channel names, types, or bits |
| Command-line tool | Snapshots of the output and the exit status | Changed messages and codes |

These layers run on a GPU, in both colour builds where a kernel carries light:

| Layer | Oracle | What it catches |
| --- | --- | --- |
| Debug channels | A ray caster on the CPU, written for the tests | A ray query whose hit or distance differs from the reference beyond a tolerance, and a wrong transform, index, or normal, including mirrored instances |
| Colour types | Integration in `f64` on the CPU, written for the tests | A wrong wavelength, density, spectrum, operation, or film matrix |
| Random numbers | The same port on the CPU, compared bit for bit | A shader that differs from the port, whose properties the layer without a GPU tests |
| Mean and error of the image | The same scene with independent samples, which give the same mean and more noise | A biased sequence, and one that does not lower the noise |
| Channel `variance` | The formula of COR-80, applied in `f64` to the passes, and the variance between images with different seeds | Wrong arithmetic, and an estimate that is too low or too high on average |
| Views | The same ray caster with the film positions of the port, the projected edges of the triangles, and the known occlusion of simple scenes | A wrong light, colour, line, or distribution of rays |
| Node files | The colours that the node gives for the UVs of the same image | A node that is ignored, that receives wrong inputs, or that changes during a render |
| Rays that leave a surface | A plane, which no ray that leaves it can hit, and a second surface close to the first, which every ray towards it hits | An offset that is too small or too large, and a check that accepts false hits or rejects real ones |
| Closed rooms | The inside of a closed box with lights outside, which is black | An offset that lets a path leave through a wall beside an edge |
| Lobes | The formulas in `f64` on the CPU, written for the tests, and the same directions exchanged | A wrong Fresnel term, density, or table lookup, and a lobe that is not reciprocal |
| `sample` against `pdf` | A chi-squared test of the histogram of directions, with a bin of its own for the rejected samples of the microfacet lobe, which point below the surface. The integral of the density and the share of that bin add up to 1 | A mismatch in a BSDF, a light, or the dome |
| Furnace | The known radiance of a constant environment | Energy that a BSDF creates or loses, and wrong weights |
| Analytic scenes | The irradiance of a sphere, rectangle, and distant light on a diffuse plane | A wrong unit, area, or density |
| One technique at a time | Agreement within the statistical error between light sampling, BSDF sampling, and both | Wrong MIS weights |
| Golden images | Committed images with a tolerance (COR-77) | A change that no other layer tests for, when it shows in the test scene |

COR-69. The furnace test uses a distant light of 360 degrees, which covers every direction. A white diffuse surface then returns the radiance of the light, both without a specular lobe and with an untinted one at any roughness. So does a white metal, because of its compensation lobe (COR-44), and a mixture of the two. Every other material returns at most that.

The comparisons allow a tolerance of 0.005 of the radiance of the light, which includes the interpolation error of COR-74. For a dielectric, they cover only the cosines $\mu$ and the indices $\eta'$ for which COR-74 meets the tolerance.

COR-70. The spectral build has these tests of its own:

- A constant reflectance under D65 renders with equal RGB components. An emission with equal energy at every wavelength is not neutral in this working space. Its expected chromaticity is computed from the functions of COR-30, whose fit moves it away from (1/3, 1/3).
- An RGB reflectance and an RGB emission return to the same RGB value through the whole renderer, within a tolerance.
- A metameric pair of tabulated reflectances looks alike under D65 and different under a blackbody of low temperature.
- Images with 1, 4, and 8 wavelengths agree within their statistical error, including one with the dispersive dielectric of the tests.
- A scene of diffuse surfaces under direct light agrees between the two colour builds in two cases: coloured surfaces under a light with a neutral colour and no colour temperature, and neutral surfaces under a coloured light whose RGB value has no negative component. A coloured light on a coloured surface differs, and so do several reflections between coloured surfaces, because a product of spectra is not a product of RGB values.

COR-71. The dome light has these tests:

- A dome without an image, and one with a constant image, give the image of the furnace test.
- The test of `sample` against `pdf` uses images with one bright texel among black ones, also at both poles and at the seam between the left and right edges.
- One bright texel lights the side of an object that faces it, for each axis, for a rotated dome, and for a scene in which Z is up. The expected direction is written by hand from the convention of SCN-73, not computed with the code under test.

COR-77. The golden images show the test scene `crates/soma-render-cli/tests/data/golden/scene.usda`. It has matte, glossy, and metal materials, the checkerboard, an emitting surface, each kind of light, and instances, some of them mirrored. There are four images:

- The RGB build, with the diagnostics.
- The spectral build.
- The RGB build with a node file in place of the checkerboard, for a region of the image.
- The solid view of the debug kernel, with every channel that is not a diagnostic.

One set of files serves every adapter, because the same seed gives the same noise (COR-42) and adapters differ only in rounding. The files are 32-bit OpenEXR images, because 8 bits would hide a small change.

The comparison follows TEST-14 of `docs/rust-coding-standards.md`. A pixel differs when an identifier or a count changes, or when a layer changes by more than its relative limit times its scale. The scale is the largest absolute value of the layer in that pixel of either image, but never less than a fixed smallest scale.

The channel `variance` has a relative limit and a smallest scale of its own. The limit is higher than that of the other layers, because the variance of a pixel depends more strongly than its mean on rounding and on tiny changes of the scene. The smallest scale is lower, because the variance of a dark pixel is far below the smallest scale of the other layers.

A few pixels may differ, because rounding can move a ray to another surface. The test of each image measures that effect by moving the camera by about a rounding error. Another test checks that the RGB image exceeds the allowance when any one light of the scene is 2 percent brighter.

The images do not reveal a change without an effect in this scene, such as a shadow ray that ends slightly too early.

## 15. Open Questions

| Label | Question | Needed by |
| --- | --- | --- |
| `COQ-3` | Is `spectral` the right default of `--color`? It is the more accurate build and the noisier one | The option `--color` |
| `COQ-4` | Can the CPU device of `slango`, its feature `cpu`, run the statistical tests in CI? | Nothing waits for it |
| `COQ-6` | Does "compile time" in `DEC-7` mean the compile time of Slang, with one binary for both colour builds (COR-26)? | The two colour builds |
| `COQ-8` | Which spacing of the index axis keeps the albedo table within the tolerance of COR-69 outside the index range of COR-74? | Nothing in `M1` waits for it |
| `COQ-11` | Which term does the triangle test need in COR-55 for a driver that computes the edge functions in single precision? A narrow triangle can need more than $8u$ there. | GPU tests on a newer version of lavapipe |

## 17. Security Considerations

A node file and the files that it imports are programs that run on the GPU, so a user runs only those from a source that they trust (PRP-27). A scene file cannot name a node file, and the renderer never derives a path of Slang code from a scene.

The checks of COR-61 find mistakes, such as code that does not compile, a shader parameter that nothing sets, or a compiled module that can be out of date. They do not show that a file is safe. A file that passes them can still have these effects, which the renderer does not prevent:

- An endless loop can block the GPU until the driver resets it.
- An access outside the bounds of an array or a buffer can read or write other data on the GPU, because `slango` adds no bounds checks.
- A read from a `static` buffer or texture that nothing sets, or through a `DescriptorHandle` that the file makes up, can give any value. The check sees neither.

The check itself also carries a risk, because it compiles the node file. An `import` or an `#include` can make Slang read any file that the user can read, even when the node file then fails the check. An error message and `Error::shader_log` can quote lines of such a file, so a user who shares them can disclose its contents.

The directory of COR-6 is readable and writable only by the user. Another user could otherwise replace a kernel between its writing and its compilation.

## 18. Operational Considerations

`slango` builds Slang from source on the first build in a target directory. That needs `git`, CMake 3.22 or newer, Ninja, a C++20 compiler, Python 3, libclang, and network access. No option selects a prebuilt library, and `cargo check` and Clippy need the native build too.

Each CI job caches the compiled Slang, because the native build is slow. The cache has to hold the file `CACHEDIR.TAG` beside the folder `slang-src`, because the build ignores the folder without that file. `.github/workflows/ci.yml` defines the rest of the caching.

A user who builds the tool needs the same tools. A person who only runs the binary needs Linux with glibc, `libvulkan.so.1`, and a Vulkan driver with ray queries, because Slang is linked statically.

COR-60 rejects a backslash in the path of a node file, so an absolute Windows path does not work. On Windows, `slango` uses Direct3D 12, whose settings differ from those of the check in COR-61. The renderer does not show the warnings of Slang about a node file that compiles.

The process can abort when a C++ exception escapes from Slang or slang-rhi. The tool cannot catch this, so it prints no message of its own.

## 19. References

- [BURLEY2020] Burley, "Practical Hash-based Owen Scrambling", Journal of Computer Graphics Techniques 9(4), 2020, <https://jcgt.org/published/0009/04/01/>.
- [CIE-D65] CIE, metadata of the data set for the standard illuminant D65, <https://files.cie.co.at/Publications-datasets/CIE_std_illum_D65.csv_metadata_v2.json>.
- [CYCLES] Blender Cycles, the files `sample/sobol_burley.h`, `sample/util.h`, and `tables.h` in the directory `intern/cycles/kernel/`, under Apache-2.0, <https://github.com/blender/blender/tree/main/intern/cycles/kernel>.
- [DUPUY2023] Dupuy and Benyoub, "Sampling Visible GGX Normals with Spherical Caps", Computer Graphics Forum 42(8), 2023, <https://doi.org/10.1111/cgf.14867>.
- [JAKOB2019] Jakob and Hanika, "A Low-Dimensional Function Space for Efficient Spectral Upsampling", Computer Graphics Forum 38(2), 2019, <https://rgl.epfl.ch/publications/Jakob2019Spectral>.
- [JARZYNSKI2020] Jarzynski and Olano, "Hash Functions for GPU Rendering", Journal of Computer Graphics Techniques 9(3), 2020, <https://jcgt.org/published/0009/03/02/>.
- [KULLA2017] Kulla and Conty Estevez, "Revisiting Physically Based Shading at Imageworks", ACM SIGGRAPH Courses: Physically Based Shading in Theory and Practice, 2017, <https://blog.selfshadow.com/publications/s2017-shading-course/>.
- [MESA-LAVAPIPE] Mesa, the function `lvp_build_intersect_ray_tri` in the file `src/gallium/frontends/lavapipe/lvp_nir_ray_tracing.c` at the tag `mesa-25.0.7`, under MIT, <https://gitlab.freedesktop.org/mesa/mesa/-/raw/mesa-25.0.7/src/gallium/frontends/lavapipe/lvp_nir_ray_tracing.c>.
- [MITSUBA3] Mitsuba 3, the file `include/mitsuba/core/spectrum.h`, <https://github.com/mitsuba-renderer/mitsuba3>.
- [OPTIX-TOOLKIT] NVIDIA OptiX Toolkit, the file `SelfIntersectionAvoidanceImpl.h` at commit `95670aba45819970ec06380f0ed3d7c388fcb184`, under BSD-3-Clause, <https://github.com/NVIDIA/optix-toolkit/blob/95670aba45819970ec06380f0ed3d7c388fcb184/ShaderUtil/include/OptiXToolkit/ShaderUtil/SelfIntersectionAvoidance/SelfIntersectionAvoidanceImpl.h>.
- [OWEN2020] Owen, "On dropping the first Sobol' point", 2020, <https://arxiv.org/abs/2008.08051>.
- [PBRT4] pbrt-v4, the files `src/pbrt/util/spectrum.cpp` and `src/pbrt/samplers.h`, under Apache-2.0, <https://github.com/mmp/pbrt-v4>.
- [RGB2SPEC] The reference code of [JAKOB2019], <https://github.com/mitsuba-renderer/rgb2spec>.
- [SLANG-12349] Slang, issue 12349, "[Vulkan] Global ParameterBlock resource omitted from pipeline layout when entry point has a uniform parameter", <https://github.com/shader-slang/slang/issues/12349>.
- [USDLUX] OpenUSD, the schema UsdLux, attribute `inputs:normalize` of `LightAPI`, <https://raw.githubusercontent.com/PixarAnimationStudios/OpenUSD/release/pxr/usd/usdLux/schema.usda>.
- [VEACH1997] Veach, "Robust Monte Carlo Methods for Light Transport Simulation", Ph.D. dissertation, 1997, <https://graphics.stanford.edu/papers/veach_thesis/>.
- [VEGDAHL2021] Vegdahl, "Building a Better LK Hash", 2021, <https://psychopath.io/post/2021_01_30_building_a_better_lk_hash>.
- [VULKAN-SPIRV] Khronos Group, Vulkan Specification, appendix "Vulkan Environment for SPIR-V", <https://docs.vulkan.org/spec/latest/appendices/spirvenv.html>.
- [WILKIE2014] Wilkie et al., "Hero Wavelength Spectral Sampling", Computer Graphics Forum, 2014, <https://cgg.mff.cuni.cz/publications/hero-wavelength-spectral-sampling/>.
- [WYMAN2013] Wyman, Sloan, and Shirley, `Simple Analytic Approximations to the CIE XYZ Color Matching Functions`, Journal of Computer Graphics Techniques 2(2), 2013, <https://jcgt.org/published/0002/02/01/>.
