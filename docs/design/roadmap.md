# Roadmap Design

| Field | Value |
| --- | --- |
| Status | Living document |
| Date | 2026-12-29 |
| Applies to | The milestones of Soma Render, what each needs from slang-rust, the Octane parity track, and the rework for exchangeable methods |

## 1. Scope

This document orders the work on Soma Render into milestones. `docs/design/architecture.md` owns the goals, the terms, the decisions `DEC-n`, the proposals `PRP-n`, the risks `RSK-n`, and the open questions `OPQ-n`. `docs/design/rendering-core.md` owns the proposals `COR-n`. The design document of each component holds the detail that this plan leaves out.

The owner approved the milestones, their order, and the contents that Section 3 lists (`DEC-16`, `DEC-38`). Everything else here is a proposal unless it cites a `DEC` label, including the dependencies, the exit criteria, and the lists of slang-rust features. The roadmap has no dates.

## 2. Terminology

- milestone: A set of deliverables that is finished when its exit criteria hold, labelled `M0` to `M8`.
- exit criterion: A condition that a person or a test can check, and that must hold before the milestone is finished.
- parity track: The work toward Octane parity that runs across the milestones (Section 5).

## 3. Milestones

| Milestone | Contents (approved) | Depends on (proposal) |
| --- | --- | --- |
| `M0` | Repository and founding documents | None |
| `M1` | End-to-end slice: command-line tool, USD, debug kernel, then a path tracer, OpenPBR, a basic dome light (`DEC-24`), an HDR image, and one user Slang texture | `M0`, and slang-rust 1.0.0 (`DEC-20`, PRP-24) |
| `M2` | MaterialX graphs to Slang, bindings to C++ OpenUSD (`DEC-25`), glass with dispersion (`DEC-27`), depth of field (`DEC-30`), UDIM and tiled, mipmapped textures (`DEC-38`), noise, and implicit geometry | `M1` |
| `M3` | Neural inference, ONNX import, neural materials, and the first release | `M1` for the inference, `M2` for the release |
| `M4` | Studio pipeline (`DEC-38`): Alembic, OpenColorIO, Cryptomatte, light linking, IES profiles, camera exposure, motion blur, and a Hydra render delegate | `M2` for the bindings to C++ OpenUSD and the image textures, and `M3`, because the first release comes before it |
| `M5` | The volume core, then fog, subsurface scattering, and VDB, procedural, neural, and Gaussian volumes (`DEC-27`), media that vary with the position inside glass (`DEC-33`), and neural SDFs | `M3` for the shared neural layer, `M2` for implicit geometry and transmission |
| `M6` | Many lights, path guiding, shader execution reordering, opacity micromaps, denoising, and adaptive sampling (`DEC-34`) | `M1`, and `M3` if the optional network of PRP-45 enters the renderer |
| `M7` | Python bindings and interactive viewer | `M3`, and `M6` if the preview kernel uses a denoiser |
| `M8` | Blender integration | `M7` for the interactive use of the renderer, and `OPQ-5` |

By `DEC-5` and `DEC-20`, a slang-rust release provides each missing feature before the milestone that needs it. Section 8.2 of `docs/design/architecture.md` lists what is missing, and Section 4 uses the names of that list.

## 4. Milestone Details

This section holds the detail of the milestones that are not finished. The section Project Status of `AGENTS.md` says which milestones are finished.

### 4.3. M2: Material Graphs, Glass, Noise, and Implicit Geometry

Deliverables:

- The compiler from MaterialX graphs to Slang (PRP-18).
- The crate with bindings to C++ OpenUSD (`DEC-25`).
- A USD reader on these bindings, beside the one on `openusd`.
- The transmission of OpenPBR, with refraction, dispersion through the mechanism of COR-31, and absorption for coloured glass (`DEC-27`), as `docs/design/transmission.md` specifies.
- A thin lens with depth of field (`DEC-30`), which is the first step of PRP-39.
- UDIM textures, and tiled, mipmapped textures such as `.tx` files (`DEC-38`, PRP-52).
- The first noise types, as Slang nodes.
- Implicit geometry as an extension point, so that a user can add a shape written in Slang (`DEC-12`).

| Feature of slang-rust | Use |
| --- | --- |
| Bindless access | Materials that read any number of images |
| Mipmapped textures | Filtered image textures, among them `.tx` files |
| HDR textures | HDR image textures |

Implicit geometry starts from the AABB acceleration structures that exist. Transmission extends the OpenPBR material of `M1`, so it needs no feature that slang-rust lacks and does not wait for the compiler. The same holds for the thin lens, which extends the camera of `M1`.

Exit criteria:

- A stated set of MaterialX nodes compiles, and a graph with any other node gives an error that names the node.
- The reader on the bindings and the reader on `openusd` give the same scene for every conformance scene of SCN-45 in `docs/design/scene-and-usd.md`, within the tolerance of its tests. The reader on the bindings also passes checks with another oracle, because the expected results of those scenes come from C++ OpenUSD itself. The owner can then decide whether the bindings replace `openusd`.
- Images of test materials match reference images, whose source the design document of the compiler names.
- In the spectral build, a narrow white light seen through a glass prism spreads into a spectrum. Each wavelength appears at the angle that Snell's law gives at both faces for the index of refraction at that wavelength. Images of the prism with 1, 4, and 8 wavelengths agree within their statistical error.
- Light that crosses a slab of coloured glass is absorbed as the Beer-Lambert law gives for the length of its path in the glass. The test accounts for the reflection at the two surfaces separately.
- A small, bright sphere out of focus appears as a disc with the diameter that the thin lens formula gives.
- A UDIM texture whose files each have one colour shows the colour of the right file in each tile of UV space. A missing file gives a diagnostic that names it.
- A `.tx` file and the image from which it was made give renders that agree within a stated tolerance.
- A user adds an implicit shape and a noise type with no change to the source code of the renderer.
- The compile time of scenes with many user nodes has been measured (`RSK-1`).

### 4.4. M3: Neural Materials and First Release

Deliverables:

- The shared Slang layer for neural inference (PRP-20).
- ONNX import (PRP-21).
- Neural materials (PRP-22).
- Neural sampling of materials (PRP-34).
- The first release, as `DEC-3` and `DEC-13` define it.

| Feature of slang-rust | Use |
| --- | --- |
| Mipmapped textures, from `M2` | Latent textures |
| Cooperative matrices, if the design keeps that path | The second accelerated path of PRP-20. The features that Section 8.1 of `docs/design/architecture.md` lists do not include them |

The cooperative vectors of slang-rust work only in compute shaders today, so the shaders of a ray tracing pipeline cannot use them to evaluate a neural material. `M3` therefore keeps the structure of PRP-14, in which the wavefront schedule evaluates neural materials, and the networks that sample them, in its compute shading stage. Neither this path nor the plain fallback needs a new feature.

Exit criteria:

- An imported ONNX model gives the same results as a reference ONNX runtime, within a tolerance that the design states.
- A scene with a neural material renders on the cooperative vector path and on the plain path, and the two images agree within a stated tolerance.
- An image with neural sampling of materials agrees with the one without it, within the statistical error.
- The documentation states which features add bias (`DEC-2`).
- A person who did not develop the renderer installs the tool on Linux with an NVIDIA GPU and renders an example scene from the documentation alone.
- The owner has given the explicit go-ahead to publish.

### 4.5. M4: Studio Pipeline

`DEC-38` sets the contents. The order and the use of ACES are proposals:

1. The parts of USD that the reader ignores now: light linking, IES profiles, and camera exposure.
2. OpenColorIO with ACES configurations (PRP-50).
3. Cryptomatte (PRP-51).
4. The bindings to Alembic and the reader on them, with the curves, points, and subdivision surfaces that the scene model and the kernels lack (PRP-49).
5. Motion blur, for moving objects, deforming meshes, and the camera.
6. The Hydra render delegate (PRP-53).

The parts of USD come first, because they need no new library and no feature that slang-rust lacks. OpenColorIO and Cryptomatte follow, because they change the colour conversions and the output but not the geometry. Motion blur comes after Alembic, whose animated meshes supply its test scenes.

The delegate comes last, so that a host reaches features that the command-line tool has already tested. It depends on the bindings to C++ OpenUSD of `M2` and on none of the other deliverables, so it can also be built beside them.

| Feature of slang-rust | Use |
| --- | --- |
| Motion blur | Motion in the acceleration structures, for moving objects and deforming meshes |
| Three-dimensional (3D) textures, if colours are converted on the GPU | Lookup tables of OpenColorIO |

The design of motion blur first has to check whether the ray queries of PRP-14 can trace such acceleration structures. If they cannot, motion blur needs the ray tracing pipeline that Section 6.1 places in `M6`.

Exit criteria:

- A light that is linked to one of two objects gives the other object no direct light.
- A light with an IES profile gives, in each measured direction, the relative intensity that the file states, within a stated tolerance.
- Doubling the exposure time of the camera doubles the values of the image of a still scene.
- A render with an ACES configuration matches the reference processor of OpenColorIO within a stated tolerance.
- A script that uses neither the renderer nor a compositing application reads the Cryptomatte masks from the EXR file. The coverage of each object agrees with the one computed from its geometry, within the statistical error.
- A mesh with face sets and animation gives the same image from an Alembic file as from the same scene in USD, at each of several frames. A file in the HDF5 form gives the error of PRP-49.
- The image of a moving object with motion blur agrees with the mean of a stated number of still images at times spread over the exposure, within the statistical error.
- The delegate renders a stated scene in usdview and in Blender, and each image agrees with that of the command-line tool within the statistical error.
- An edit in usdview, such as moving an object, updates the image without loading the scene again.
- The documentation names the hosts and their versions in which the delegate was tested, and it calls the delegate untested in Houdini until the tests pass there (`OPQ-9`).

### 4.6. M5: Volumes and Neural SDFs

Deliverables, in this order:

1. The volume core and its interface (`DEC-27`, PRP-33), with homogeneous media as fog and inside objects.
2. The subsurface scattering of OpenPBR, on the core.
3. Procedural volumes written in Slang.
4. Media that vary with the position inside glass (`DEC-33`, PRP-42).
5. Volumes from VDB files.
6. Gaussian volumes, and import of Gaussian splats from USD (PRP-22).
7. Neural volumes of a kind other than Gaussian volumes, on the shared layer of PRP-20.
8. Neural SDFs with safe step bounds (PRP-22).

`DEC-27` puts the core first, because the next six deliverables build on it. Procedural volumes precede VDB files, because they test a medium that varies with the position without a file reader. The media inside glass follow them directly, because they combine procedural volumes with the media inside objects. Neural SDFs do not use the core, so they can also be built beside it.

| Feature of slang-rust | Use |
| --- | --- |
| Three-dimensional (3D) textures, if the design stores grids in textures | Volumes from VDB files |

The other deliverables need no feature that slang-rust lacks. Gaussian volumes start from the acceleration structures that exist, with a box or a triangle mesh around each Gaussian. Linear swept spheres stay out (`RSK-4`).

Exit criteria:

- In a homogeneous medium that only absorbs, as fog and inside an object, the radiance along a ray falls with the distance as the Beer-Lambert law gives, within the statistical error.
- In a scene lit equally from every direction, a bounded medium that scatters light, without absorption or emission, cannot be told from the background within a stated tolerance. COR-69 is the same test for surfaces. The result also holds for a closed object with subsurface scattering, when neither its interior nor its surface absorbs light and the surface is a perfectly smooth dielectric.
- A procedural medium inside glass whose function returns a constant gives the image of the homogeneous medium with the same values, within the statistical error.
- A procedural volume and a VDB file with the same density give images that agree within a stated tolerance.
- A neural volume fitted to a known density gives the image of that density within a stated tolerance.
- A user adds a kind of volume with no change to the source code of the renderer.
- A splat file and a neural SDF each render in one scene with ordinary meshes and lights.
- On a test shape with a known surface, a neural SDF shows no holes from steps that are too long.
- The documentation states what each primitive and each kind of volume approximates.

### 4.7. M6: Light Transport and Performance

Deliverables:

- Sampling of many lights.
- The interface for path guiding and a first method without a neural network (PRP-35).
- Shader execution reordering and opacity micromaps.
- The denoiser interface and a first denoiser behind it (`DEC-26`, PRP-31).
- The interface for sample allocation, with uniform sampling and the adaptive method in two rounds behind it (`DEC-34`, PRP-47, PRP-44).
- Optional: the experiment with a small network that estimates the noise (`DEC-34`, PRP-45). It starts after adaptive sampling works, and the milestone can finish without it.

| Feature of slang-rust | Use |
| --- | --- |
| Shader execution reordering | Grouping similar rays before shading |
| Opacity micromaps | Fewer any-hit calls on cut-out textures |
| Indirect dispatch | Stages sized by the number of live paths, which leaves out the finished pixels of adaptive sampling |
| Timestamps | Measuring each stage on the GPU |
| Native handles, if the denoiser is an external library | Sharing buffers without a copy through the CPU |

Exit criteria:

- Each technique can be switched off, and its effect on time and noise is measured on a stated set of scenes. One of them has caustics from a small, bright light, so that the owner can answer `OPQ-7`.
- With denoising off, many-light sampling and guiding converge to the image of the basic path tracer, or the documentation states their bias.
- Adaptive sampling has a lower error than uniform sampling at equal render time, including the pilot round, on a stated set of scenes. The mean of its images over many seeds agrees with a long render with uniform sampling within the statistical error.
- Data channels stay free of denoising (`DEC-26`).
- A second denoiser and a second method of path guiding can each replace the first one with no change to the source code of the renderer.

### 4.8. M7: Python Bindings and Viewer

Deliverables:

- Python bindings.
- An interactive viewer that shows a render as it progresses.
- The preview kernel (`DEC-28`, PRP-37), with the first radiance cache of PRP-38 if the design chooses one.
- The documented Rust library. `DEC-13` puts it after the first release, and its place in this milestone is a proposal.

| Feature of slang-rust | Use |
| --- | --- |
| Output to a window from the backend `rhi`, or native handles to share an image with a window library | The viewer |
| Fences | Showing one pass while the next one runs |

Exit criteria:

- A Python program loads a scene, changes it, and renders it to an array.
- Moving the camera in the viewer cancels the running pass and starts a new image (PRP-7).
- On a stated set of scenes, the preview kernel has a lower measured error than the path tracer at the same short render time. The documentation states how its image differs from that of the converged path tracer.
- The command-line tool renders with the preview kernel, and the EXR file holds the names that PRP-36 requires.

### 4.9. M8: Blender

The deliverable is the Blender integration of `DEC-10`. `OPQ-5` decides its route, so the features that it needs from slang-rust are not known yet.

Exit criteria:

- Blender renders a scene with Soma Render, both as a final image and in the viewport.
- An edit in Blender updates the scene model without loading the whole scene again (PRP-4).

### 4.10. Work Without a Milestone

These items have a decision or a proposal but no milestone yet:

- Training neural models in the renderer (`DEC-8`). Gradients and Adam exist in slang-rust. Neural path guiding (PRP-35), the neural radiance cache (PRP-38), and neural Russian roulette and splitting (PRP-46) wait for it.
- Russian roulette and splitting (`DEC-34`, PRP-46). Its first method uses no neural network and does not wait for training.
- Interfaces for the features of Section 6.2 (`DEC-35`, PRP-48).
- Materials and whole kernels as extension points (`DEC-12`).
- The later debug views of PRP-12.
- Toon shading and stylized rendering for the look of animation (`DEC-17`, PRP-28). They depend on the path tracer of `M1`, and user-written styles wait for materials as an extension point.
- Animated sequences (`DEC-18`), except for motion blur, which `M4` holds. Preventing flicker between frames is separate work from frame ranges.
- The kinds of EXR file, the formats, and the render delegates that `DEC-38` leaves without a milestone. The proposed route for FBX is the library ufbx, which reads the files without the FBX SDK of Autodesk (Section 4.2 of `docs/research/studio-formats.md`).
- The steps of PRP-39 after the thin lens (`DEC-30`). The compound lens needs the refraction and the dispersion of `M2`, and the others need only the interface of PRP-40.
- Cameras that users write in Slang (`DEC-30`, PRP-41).
- Gradient-index media (`DEC-33`, PRP-43). They come after `M5`, and a research document first has to show whether a method finds small lights at an acceptable cost.
- Thin-walled glass and thin films, after the first version of glass (`DEC-32`).
- Platforms other than Linux with NVIDIA, and scenes larger than GPU memory. The first releases leave both out (`DEC-13`, `DEC-14`).

## 5. Octane Parity Track

`DEC-15` defines this track, which has no completion milestone. The owner chose the areas of the table, except the area of volumes and media, which is a proposal that follows from `DEC-27`. The other two columns are proposals, except for the contents that Section 3 lists.

| Area | First step | What follows |
| --- | --- | --- |
| Cameras | One camera in `M1`, depth of field in `M2`, exposure and motion blur in `M4` | The later steps of PRP-39, and further camera models |
| Lights | Sphere, rectangle, and distant lights in `M1`, light linking and IES profiles in `M4`, many lights in `M6` | Further light types |
| Environments | The dome light in `M1` | Sky models and further environment types |
| AOVs | The debug channels in `M1`, Cryptomatte in `M4` | Light and material passes |
| Denoising | `M6` | Further denoisers (PRP-32) |
| Material types | OpenPBR in `M1`, MaterialX graphs and glass in `M2`, subsurface scattering in `M5` | Material types that OpenPBR does not cover |
| Volumes and media | `M5` | Gradient-index media (PRP-43), meshes converted to volumes, AOVs of volumes, and volumetric spotlights |
| Textures | One user texture in `M1`, image textures, including UDIM, in `M2` | Further procedural textures |
| Noise | `M2` | The remaining noise types |
| Implicit geometry | `M2` | The remaining shapes and operations |

`docs/research/octane-inventory.md` lists the features of Octane in each area and proposes a treatment for each. No document claims a degree of parity, for the reason that Section 1 of the inventory gives.

## 6. Exchangeable Methods for Existing Features

The owner approved the features and milestones of Section 6.1, the features of Section 6.2, and the two features that Section 6.3 leaves without an interface (`DEC-35`). The other columns and remarks are proposals, except where they cite a `DEC` label. PRP-48 describes the general pattern.

### 6.1. Features with a Planned Second Method

The milestone that builds the second method also reworks the feature:

| Feature | Second method | Milestone | What has to change |
| --- | --- | --- | --- |
| Camera | The thin lens (PRP-39) | `M2` | The interface returns only a ray, and PRP-40 gives its new form. The debug kernel and its wireframe view use the pinhole camera directly |
| User textures | Several nodes in one scene, and image textures | `M2` | A kernel has one texture type (COR-59). Several types in one scene need a choice during the render, such as dynamic dispatch, which slang-rust does not offer yet |
| Geometry | Implicit shapes (`DEC-12`) | `M2` | The hit data, the ray offsets of COR-55, and the ray query assume triangles |
| USD reader | The reader on C++ OpenUSD (`DEC-25`) | `M2` | The reader is one function without a trait (SCN-3) |
| Materials | MaterialX graphs (PRP-18), and neural materials (PRP-22) | `M2` and `M3` | A kernel has one BSDF type with fixed inputs (COR-36), and no state for a missing exact density (PRP-15) |
| Sampling of directions | Path guiding (PRP-35) | `M6` | The BSDF alone chooses the direction, and the neural sampling of materials in `M3` (PRP-34) can stay inside it. Glass uses all four random numbers of its set (COR-78), so a further choice needs another set |
| Choice of a light | Many lights | `M6` | The sampling of the dome light belongs to the same interface. The choice gets the position and not the normal. The search for the lights that a ray meets is outside the interface, and it visits every light. The kernel names the sampler `UniformLights` directly, and its buffers are fixed |
| Ray tracing backend | A ray tracing pipeline (COR-37) | `M6` | The debug kernel does not use the interface of the tracing stage |
| Integrators | The preview kernel (PRP-37) | `M7` | The kernel is a Rust enum, and each kernel has its own buffers and stages |
| Tone mapping | Open. The viewer needs tone mapping for a display. The display transforms of OpenColorIO (PRP-50) are a candidate, and choosing them would move this rework to `M4` | `M7` | The PNG preview has a fixed curve, and only the exposure is a setting (COR-63) |

### 6.2. Features without a Milestone

An interface for these features would let researchers compare methods:

| Feature | Second method | Obstacle |
| --- | --- | --- |
| Russian roulette (COR-47) | The methods of PRP-46 | Splitting needs the changes to the queues that PRP-46 lists |
| Wavelength sampling (COR-28) | A density that follows the sensitivity of the eye (COR-28) | The density has to be applied after the rotation, or COR-29 no longer holds |
| Sample sequences (COR-42) | Open | Every random choice depends on the layout of the sets (COR-78), and the golden images change |
| Conversion of RGB to spectra (COR-33) | Open | The spectra on the GPU are stored as the coefficients of the present method |
| Pixel filter, a box now (COR-78) | Open | A filter that weights the samples needs the sum of the weights in the film |

### 6.3. Features That Stay Fixed

The MIS weights (COR-29, COR-46) and the compensation for multiple scattering (COR-44) get no interface, because they are part of the path state and of the lobes, and no document names a second method.

The proposal is to leave image formats without an interface too, because the type of the file already selects the code that reads or writes it.
