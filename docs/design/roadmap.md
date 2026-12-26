# Roadmap Design

| Field | Value |
| --- | --- |
| Status | Living document |
| Date | 2026-12-26 |
| Applies to | The milestones of Soma Render, what each needs from slang-rust, and the Octane parity track |

## 1. Scope

This document orders the work on Soma Render into milestones. `docs/design/architecture.md` owns the goals, the terms, the decisions `DEC-n`, the proposals `PRP-n`, the risks `RSK-n`, and the open questions `OPQ-n`. `docs/design/rendering-core.md` owns the proposals `COR-n`. The design document of each component holds the detail that this plan leaves out.

The owner approved the milestones, their order, and the contents that Section 3 lists (`DEC-16`). Everything else here is a proposal unless it cites a `DEC` label, including the dependencies, the exit criteria, and the lists of slang-rust features. The roadmap has no dates.

## 2. Terminology

- milestone: A set of deliverables that is finished when its exit criteria hold, labelled `M0` to `M7`.
- exit criterion: A condition that a person or a test can check, and that must hold before the milestone is finished.
- parity track: The work toward Octane parity that runs across the milestones (Section 5).

## 3. Milestones

| Milestone | Contents (approved) | Depends on (proposal) |
| --- | --- | --- |
| `M0` | Repository and founding documents | None |
| `M1` | End-to-end slice: command-line tool, USD, debug kernel, then a path tracer, OpenPBR, a basic dome light (`DEC-24`), an HDR image, and one user Slang texture | `M0`, and slang-rust 1.0.0 (`DEC-20`, PRP-24) |
| `M2` | MaterialX graphs to Slang, bindings to C++ OpenUSD (`DEC-25`), noise, and implicit geometry | `M1` |
| `M3` | Neural inference, ONNX import, neural materials, and the first release | `M1` for the inference, `M2` for the release |
| `M4` | Gaussian volumes and neural SDFs | `M3` for the shared neural layer, `M2` for implicit geometry |
| `M5` | Many lights, path guiding, shader execution reordering, opacity micromaps, and denoising | `M1` |
| `M6` | Python bindings and interactive viewer | `M3` |
| `M7` | Blender integration | `M6` for the interactive use of the renderer, and `OPQ-5` |

By `DEC-5` and `DEC-20`, a slang-rust release provides each missing feature before the milestone that needs it. Section 8.2 of `docs/design/architecture.md` lists what is missing, and Section 4 uses the names of that list.

## 4. Milestone Details

### 4.1. M0: Repository and Documents

The deliverables are the repository with its checks, the skeleton crate `soma-render`, and the founding documents. The milestone needs nothing from slang-rust.

Exit criteria:

- `just check` passes, and the CI run of the branch succeeds.
- The owner has read the proposals of `docs/design/architecture.md` that `M1` relies on.

### 4.2. M1: End-to-End Slice

This milestone proves that the parts of the renderer work together, with a minimal version of each. The debug kernel comes before the path tracer, because it shows errors in the scene, the camera, and the geometry without light transport.

Deliverables, for which COR-72 gives the order of the work:

- A command-line tool that reads a small USD scene and writes an image.
- The debug kernel with the channels of PRP-9.
- A basic path tracer with the diagnostics of PRP-11.
- One OpenPBR material (PRP-17).
- A basic dome light with an HDR image (`DEC-24`).
- An HDR image file.
- One user-written Slang texture that replaces a built-in one.

As designed, `M1` needs no feature that slang-rust 1.0.0 lacks. A generated wrapper module selects the user texture and the colour type of `DEC-7` (COR-7). The dome image (COR-50) and the image output (PRP-8) use storage buffers instead of HDR textures.

Indirect dispatch would let the wavefront schedule size each stage by the number of live paths. Without it, a stage can run at full size and skip finished paths.

Exit criteria:

- One command renders the test scene to an HDR image, in the spectral build and in the RGB build.
- The debug channels of the test scene match reference images.
- The statistical tests of the OpenPBR material and of the dome light find no mismatch between `sample` and `pdf`.
- The user texture replaces the built-in one with no change to the source code of the renderer.

### 4.3. M2: Material Graphs, Noise, and Implicit Geometry

Deliverables:

- The compiler from MaterialX graphs to Slang (PRP-18).
- The crate with bindings to C++ OpenUSD (`DEC-25`).
- A USD reader on these bindings, beside the one on `openusd`.
- The first noise types, as Slang nodes.
- Implicit geometry as an extension point, so that a user can add a shape written in Slang (`DEC-12`).

| Feature of slang-rust | Use |
| --- | --- |
| Bindless access | Materials that read any number of images |
| Mipmapped textures | Filtered image textures |
| HDR textures | HDR image textures |

Implicit geometry starts from the AABB acceleration structures that exist.

Exit criteria:

- A stated set of MaterialX nodes compiles, and a graph with any other node gives an error that names the node.
- The reader on the bindings and the reader on `openusd` give the same scene for every conformance scene of SCN-45 in `docs/design/scene-and-usd.md`, within the tolerance of its tests. The reader on the bindings also passes checks with another oracle, because the expected results of those scenes come from C++ OpenUSD itself. The owner can then decide whether the bindings replace `openusd`.
- Images of test materials match reference images, whose source the design document of the compiler names.
- A user adds an implicit shape and a noise type with no change to the source code of the renderer.
- The compile time of scenes with many user nodes has been measured (`RSK-1`).

### 4.4. M3: Neural Materials and First Release

Deliverables:

- The shared Slang layer for neural inference (PRP-20).
- ONNX import (PRP-21).
- Neural materials (PRP-22).
- The first release, as `DEC-3` and `DEC-13` define it.

| Feature of slang-rust | Use |
| --- | --- |
| Mipmapped textures, from `M2` | Latent textures |
| Cooperative matrices, if the design keeps that path | The second accelerated path of PRP-20. The features that Section 8.1 of `docs/design/architecture.md` lists do not include them |

The cooperative vectors of slang-rust work only in compute shaders today, so the shaders of a ray tracing pipeline cannot use them to evaluate a neural material. `M3` therefore keeps the structure of PRP-14, in which the wavefront schedule evaluates neural materials in its compute shading stage. Neither this path nor the plain fallback needs a new feature.

Exit criteria:

- An imported ONNX model gives the same results as a reference ONNX runtime, within a tolerance that the design states.
- A scene with a neural material renders on the cooperative vector path and on the plain path, and the two images agree within a stated tolerance.
- The documentation states which features add bias (`DEC-2`).
- A person who did not develop the renderer installs the tool on Linux with an NVIDIA GPU and renders an example scene from the documentation alone.
- The owner has given the explicit go-ahead to publish.

### 4.5. M4: Gaussian Volumes and Neural SDFs

Deliverables:

- Gaussian volumes, and import of Gaussian splats from USD (PRP-22).
- Neural SDFs with safe step bounds (PRP-22).

This milestone starts from the acceleration structures that exist, with a box or a triangle mesh around each Gaussian, so it needs no feature that slang-rust lacks. Linear swept spheres stay out (`RSK-4`).

Exit criteria:

- A splat file and a neural SDF each render in one scene with ordinary meshes and lights.
- On a test shape with a known surface, a neural SDF shows no holes from steps that are too long.
- The documentation states what each primitive approximates.

### 4.6. M5: Light Transport and Performance

Deliverables:

- Sampling of many lights.
- Path guiding, which learns where light comes from and sends more paths there.
- Shader execution reordering and opacity micromaps.
- The denoiser interface and a first denoiser behind it (`DEC-26`, PRP-31).

| Feature of slang-rust | Use |
| --- | --- |
| Shader execution reordering | Grouping similar rays before shading |
| Opacity micromaps | Fewer any-hit calls on cut-out textures |
| Indirect dispatch | Stages sized by the number of live paths |
| Timestamps | Measuring each stage on the GPU |
| Native handles, if the denoiser is an external library | Sharing buffers without a copy through the CPU |

Exit criteria:

- Each technique can be switched off, and its effect on time and noise is measured on a stated set of scenes.
- With denoising off, many-light sampling and guiding converge to the image of the basic path tracer, or the documentation states their bias.
- Data channels stay free of denoising (`DEC-26`).
- A second denoiser can replace the first with no change to the source code of the renderer.

### 4.7. M6: Python Bindings and Viewer

Deliverables:

- Python bindings.
- An interactive viewer that shows a render as it progresses.
- The documented Rust library. `DEC-13` puts it after the first release, and its place in this milestone is a proposal.

| Feature of slang-rust | Use |
| --- | --- |
| Output to a window from the backend `rhi`, or native handles to share an image with a window library | The viewer |
| Fences | Showing one pass while the next one runs |

Exit criteria:

- A Python program loads a scene, changes it, and renders it to an array.
- Moving the camera in the viewer cancels the running pass and starts a new image (PRP-7).

### 4.8. M7: Blender

The deliverable is the Blender integration of `DEC-10`. `OPQ-5` decides its route, so the features that it needs from slang-rust are not known yet.

Exit criteria:

- Blender renders a scene with Soma Render, both as a final image and in the viewport.
- An edit in Blender updates the scene model without loading the whole scene again (PRP-4).

### 4.9. Work Without a Milestone

These items have a decision or a proposal but no milestone yet:

- Sample sequences with less noise, in place of the independent random numbers of COR-42. `DEC-26` says when they come. Unlike a denoiser, they add no blur. Their design states whether they add bias (`DEC-2`) and whether the variance estimate of COR-56 still holds, because that estimate assumes independent samples.
- Training neural models in the renderer (`DEC-8`). Gradients and Adam exist in slang-rust.
- Materials and whole kernels as extension points (`DEC-12`).
- The later debug views of PRP-12.
- Toon shading and stylized rendering for the look of animation (`DEC-17`, PRP-28). They depend on the path tracer of `M1`, and user-written styles wait for materials as an extension point.
- Animated sequences (`DEC-18`). Preventing flicker between frames is separate work from frame ranges and motion blur. Motion blur is in the Cameras row of Section 5.
- Platforms other than Linux with NVIDIA, and scenes larger than GPU memory. The first releases leave both out (`DEC-13`, `DEC-14`).

## 5. Octane Parity Track

`DEC-15` defines this track, which has no completion milestone. The owner chose the areas of the table. The other two columns are proposals, except for the contents that Section 3 lists.

| Area | First step | What follows |
| --- | --- | --- |
| Cameras | One camera in `M1` | Further camera models, and motion blur, which slang-rust lacks |
| Lights | The lights of the test scene in `M1`, many lights in `M5` | Further light types |
| Environments | The dome light in `M1` | Sky models and further environment types |
| AOVs | The debug channels in `M1` | Light and material passes |
| Denoising | `M5` | Further denoisers (PRP-32) |
| Material types | OpenPBR in `M1`, MaterialX graphs in `M2` | Material types that OpenPBR does not cover |
| Textures | One user texture in `M1`, image textures in `M2` | Further procedural textures |
| Noise | `M2` | The remaining noise types |
| Implicit geometry | `M2` | The remaining shapes and operations |

`docs/research/octane-inventory.md` lists the features of Octane in each area and proposes a treatment for each. No document claims a degree of parity, for the reason that Section 1 of the inventory gives.
