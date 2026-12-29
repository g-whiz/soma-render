# Architecture Design

| Field | Value |
| --- | --- |
| Status | Living document |
| Date | 2026-12-29 |
| Applies to | The goals, scope, component boundaries, decisions, and risks of Soma Render |

## 1. Scope

Soma Render is a free and open source path tracer that runs on the graphics processing unit (GPU), written in Rust and Slang. This document states its goals, the owner's decisions, and the proposed architecture. `docs/design/roadmap.md` orders the work into the milestones `M0` to `M8`, and each component gets its own design document before its code.

Section 10 holds the owner's decisions, labelled `DEC-n`. A paragraph labelled `PRP-n` is a proposal that the owner has not decided, and a design document that relies on it cites its label. `docs/design/rendering-core.md` owns the labels `COR-n`, `docs/design/scene-and-usd.md` owns the labels `SCN-n`, and `docs/design/transmission.md` owns the labels `TRN-n`.

Statements about other projects hold as of 2026-12-24, those about slang-rust and the USD readers as of 2026-12-25, and those in PRP-49 to PRP-53 as of 2026-12-29. No technique in this document has been benchmarked in Soma Render.

## 2. Terminology

This document adds these terms to those of Section 2.2 of `docs/writing-documentation.md`:

- USD: Universal Scene Description, the scene format of the OpenUSD project.
- MaterialX: An open format for material and texture node graphs.
- OpenPBR: A surface shading model with a fixed set of parameters, such as base colour and roughness [OPENPBR].
- BSDF: Bidirectional scattering distribution function, which says how much light a surface scatters from one direction to another.
- pdf: Probability density function, here of the directions or positions that a sampling function returns.
- unbiased: Said of an estimate whose expected value is the exact solution, so that its error is noise only.
- AOV: Arbitrary output variable, an image that the renderer writes beside the final image, such as depth.
- kernel: The part of the renderer that decides what each pixel computes, as in Octane, such as path tracing. A Slang entry point is called a compute shader, never a kernel.
- debug kernel: A kernel without light transport that shows scene data or a solid view with basic lighting.
- debug channel: One quantity that the debug kernel can show, such as the shading normal.
- preview kernel: A path tracing kernel that accepts bias in exchange for speed, for previews in a viewport.
- sample allocation: The choice of how many samples each pixel gets. It does not include the choice of the points inside a sample, which come from the Sobol sequences of COR-42.
- uniform sampling: Sample allocation that gives every pixel the same number of samples.
- adaptive sampling: Sample allocation that gives noisier pixels more samples than the other pixels.
- pilot round: The first round of adaptive sampling, which measures the noise of each pixel.
- main round: The second round of adaptive sampling, whose number of samples for each pixel follows from the pilot round.
- noise map: An image with the estimated noise of each pixel.
- splitting: Continuing one path as several copies that share its weight, so that the expected value does not change.
- path guiding: Sampling that learns where light comes from and sends more paths there.
- radiance cache: Stored estimates of the light at points of the scene, which a kernel reads instead of tracing a path further.
- film settings: The resolution and the region of the image.
- imager: The step that turns the accumulated result into a displayable image, such as exposure and tone mapping.
- guide image: An image that a denoiser reads beside the rendered image, such as the normals.
- render target: The object that combines a camera, a kernel, film settings, and AOVs.
- Slang node: A function in Slang with declared inputs and outputs that a node graph can use.
- node library: A set of Slang nodes that scenes refer to by name.
- wavefront schedule: A schedule that runs each tracing stage for many paths before the next stage starts.
- MLP: Multilayer perceptron, a small neural network of fully connected layers.
- ONNX: Open Neural Network Exchange, a file format for trained models.
- SDF: Signed distance function, which gives the distance from a point to a surface.
- medium: The description of how light is absorbed, scattered, or emitted inside a volume.
- gradient-index medium: A medium whose index of refraction varies continuously with the position, so light bends inside it.
- thin lens: An idealized lens without thickness, which focuses on one distance and blurs what is nearer or farther.
- compound lens: A lens that consists of several glass elements.
- phase function: A function that says how the light that a medium scatters is distributed over the directions.
- VDB: A file format for sparse volumes.
- Alembic: A file format for baked, animated geometry. Its files have the form Ogawa or the older form HDF5.
- face set: A named group of faces of a mesh in an Alembic file.
- UDIM: A numbering of image files, each of which covers one tile of UV space, so that one texture can consist of many files.
- ACES: The colour encoding system of the Academy of Motion Picture Arts and Sciences, a set of colour spaces and display transforms for film production.
- OpenColorIO: A library that converts colours as a configuration file describes, such as one for ACES.
- Cryptomatte: A convention for storing masks of objects and materials in an EXR file, with the partial coverage of each pixel.
- IES profile: A file with the measured distribution of the light of a lamp over the directions, in a format of the Illuminating Engineering Society.
- light linking: Choosing which objects a light affects.
- Hydra: The rendering interface of OpenUSD.
- render delegate: A plugin through which an application that uses Hydra renders with a given renderer.
- host: An application that loads a renderer as a plugin, such as Houdini or Blender.
- cooperative vector: A vector that a GPU multiplies with a matrix in memory in one operation, used to evaluate small neural networks.
- stylized rendering: Rendering that aims for a chosen look, such as that of animation, instead of physical accuracy.
- toon shading: A form of stylized rendering that shows surfaces in a few flat colour bands, often with outlines.

## 3. Goals

The owner set these goals:

1. USD is the first-class scene format.
2. MaterialX is the first-class material format.
3. Slang is at the core of every engine component.
4. Users extend the engine with their own Slang nodes.
5. The implementation is in Rust and Slang, on the crates of the sibling project slang-rust. `DEC-6` states when a C++ library is allowed, and `DEC-25` when one is preferred.
6. Soma Render eventually reaches parity with Octane, including noise types and implicit geometry, with Slang where Octane uses Open Shading Language (OSL). `DEC-15` gives the measure.
7. Neural primitives are first-class, and the renderer is a place to bring graphics research into production rendering.
8. Soma Render integrates with Blender.
9. The renderer makes thorough use of GPU hardware acceleration, notably on NVIDIA.

## 4. Renderer Structure

### 4.1. Render Target

PRP-1. A render target is the unit that the renderer executes. Its camera, kernel, film settings, and AOVs can each be replaced without changing the others. This follows the structure of the Octane documentation [OCTANE-KERNELS], which `DEC-9` names as a model.

The imager is a setting of the output (COR-63), because it changes only how a finished image is shown.

PRP-2. Settings that every kernel has are defined in one place, and a kernel declares only its own settings. A setting such as the number of samples then has one name and one default.

PRP-3. Each debug channel is defined once, and both the debug kernel and the AOVs use that definition, so a quantity cannot differ between a debug view and an AOV.

This diagram shows the proposed flow from the input files to an image:

```text
USD file -> USD reader -> scene model -> GPU scene data --+
                              |                           |
MaterialX graph -> compiler --+-> Slang modules ----------+
user Slang nodes (node library) ------^                   |
                                                          v
render target: camera + kernel + film settings -> pass buffers
                                                          |
                                     imager and AOVs <----+
                                            |
                                       image files
```

### 4.2. Scene Model

PRP-4. Soma Render has its own scene model, which accepts incremental edits, such as moving one object. USD readers sit behind an interface, in a crate of their own (`DEC-19`), and the rest of the renderer uses no USD library or type. A reader can then be replaced, and Blender can later edit the scene without a USD file.

PRP-5. The first reader uses the Rust crate `openusd` [OPENUSD-RS], and `DEC-25` covers its possible replacement. SCN-32 gives the reasons for choosing it over the crate `layerstack` [LAYERSTACK]. Tests use the C++ OpenUSD library as the reference for what a file means.

PRP-6. The renderer reports an error for a scene that does not fit in GPU memory, because the first releases do not stream scene data (`DEC-14`).

`DEC-38` calls for Alembic. The route is a proposal.

PRP-49. Bindings to the official C++ library of Alembic [ALEMBIC], which is under BSD-3-Clause, form a crate of their own (`DEC-23`, `DEC-25`). A separate reader on these bindings fills the scene model, because PRP-30 keeps the bindings free of the GPL crates. It reads Ogawa files with meshes, subdivision surfaces, curves, points, cameras, transforms, and face sets. A file in the HDF5 form gives an error that names the form.

The reader does not use usdAbc, the Alembic plugin of OpenUSD, because that plugin drops face sets, which can hold the assignment of materials to faces (Section 4.1 of `docs/research/studio-formats.md`).

The scene model and the kernels need curves, points, and subdivision surfaces before the reader can deliver them. The design also has to settle how a scene names an Alembic file and how a face set gets its material.

### 4.3. Progressive Rendering

PRP-7. A render proceeds in passes, can be cancelled between passes, and writes one buffer per pass. A caller can show a partial image, and the deep Blender integration of `DEC-10` needs all three properties. Adding them after the kernels exist would change every kernel.

### 4.4. Image Output

PRP-8. The renderer accumulates into a storage buffer and writes the high dynamic range (HDR) image from it. The missing HDR textures of slang-rust (Section 8.2) therefore do not delay the first image.

PRP-51. The renderer writes Cryptomatte (`DEC-38`) without a further library (Section 6 of `docs/research/studio-formats.md`). The film has to store several identifiers with their coverage for each pixel, because the identifiers of PRP-10 hold only one.

### 4.5. Denoising

`DEC-26` calls for exchangeable denoisers. The place of the denoising step and the details of its inputs are a proposal.

PRP-31. Denoising is a step between the accumulated HDR image and the imager. The guide images are channels of COR-22, with `variance` as the noise level (`DEC-29`). The denoised image is also an HDR image, and the renderer writes it beside the original one.

The design of the interface has to settle how to treat edges, where guide images taken at the pixel centre (COR-22) can disagree with an image averaged over the pixel.

The interface has optional inputs for the images and guide images of neighbouring frames. A denoiser that handles only single images does not read them.

PRP-32. These candidates follow the first denoiser: the OptiX denoiser of NVIDIA, a neural network of the project's own in Slang, and denoisers that researchers write. The licence of OptiX has to be checked against `DEC-21` and `RSK-6`. A neural denoiser in Slang reuses the shared Slang layer of PRP-20 and the ONNX import of PRP-21.

### 4.6. Exchangeable Methods

`DEC-35` calls for exchangeable methods, and for building each interface together with its second method, because one implementation does not show which shape the interface needs. SIMP-1 and SIMP-2 of `docs/rust-coding-standards.md` ask for the same in Rust code. The rest of the pattern is a proposal.

PRP-48. A feature gets an interface when a second method is planned, or when researchers would compare methods. The Slang interfaces of COR-36 exist already, and each changes with its second method.

A method inside a kernel is chosen when Slang compiles the kernel, through a link-time type as for the colour type and the user texture (COR-7), so the choice costs no time during the render. Each combination compiles on its own, which adds to `RSK-1`. The exception is a feature of which one scene uses several methods at once, such as textures.

A method with buffers of its own also needs a part in Rust that creates and binds them. That part is fixed for each kernel now, so the interface has to cover it too.

Each method states whether it adds bias, and one that does gets a row in the table of COR-57 and is a biased feature under PRP-36. The EXR file names the method that ran. The default method stays the same until a measurement supports a change.

Methods are compared at equal render time as well as at equal sample counts, because a method can lower the noise of each sample and still cost more time than it saves.

An exchangeable method is not automatically one that users can write. `DEC-12` and later decisions name the extension points.

### 4.7. Hydra Render Delegate

`DEC-38` calls for a Hydra render delegate. How it is built and tested is a proposal.

PRP-53. The delegate is a thin C++ plugin over a C interface to the renderer library. It probably has to be built for each host version (Section 8.1 of `docs/research/studio-formats.md`). It turns each change that Hydra reports into an edit of the scene model (PRP-4), so an edit does not load the scene again.

The delegate is developed and tested first with usdview, the viewer of OpenUSD, and then in Blender, because both are free. Houdini follows when a licence is available (`OPQ-9`). `OPQ-10` covers the licence of the delegate in a proprietary host.

## 5. Kernels

### 5.1. Debug Kernel

`DEC-9` calls for the debug kernel. What it shows is a proposal.

PRP-9. The first version of the debug kernel shows these channels and views:

| Group | Channels |
| --- | --- |
| Geometry | Geometric, smooth, and shading normals, tangent normal, depth, position, UV, tangent, barycentrics, front and back faces |
| Identifiers | Material, object, instance, and primitive |
| Material | Base colour, roughness, metallic, index of refraction (IOR), opacity, emission |
| Views | Wireframe alone or over another view, ambient occlusion, and a solid view |

The solid view is lit by studio lights. A MatCap, which is an image that maps a normal to a colour, can light it once image textures exist. The surfaces of the solid view are coloured by material, by object, at random, or by texture, similar to the Workbench view of Blender.

PRP-10. Identifiers are sampled at the pixel centre without filtering by default, because an average of two identifiers names a third object. Data channels bypass tone mapping and denoising, so a pixel holds the value that the renderer computed.

PRP-11. Three diagnostics arrive with the path tracer, because they describe its samples: detection of invalid pixels, the sample count, and the variance.

PRP-12. These views come later: cavity, X-ray, outline, motion vectors, heatmaps of ray count and cost, path inspection, and furnace and chi-squared views of a BSDF. A furnace view shows whether a BSDF gains or loses energy, and a chi-squared view shows whether its samples follow its pdf.

### 5.2. Path Tracing Kernel

PRP-13. The stages of the path tracer, such as generating camera rays, intersecting, shading, and sampling lights, are Slang interfaces. The first schedule is a wavefront schedule. It can be replaced without changing the stages, because published comparisons of schedules differ by scene [LAINE2013] [ROOT2026].

PRP-14. Compute shaders trace the rays, with ray queries, and do the shading. Tracing is a stage of its own, so ray tracing pipelines can replace the ray queries later (COR-37). Neural materials are evaluated in the shading stage, because the cooperative vectors of slang-rust work in compute shaders only (Section 8.1).

### 5.3. Sampling

PRP-15. In every sampling interface, such as that of a BSDF or a light, `pdf` returns the density with which `sample` generates its results. An implementation that cannot compute this density declares the state "no exact pdf", so that the integrator can avoid weights that rely on the density, such as those of multiple importance sampling.

`DEC-28` calls for neural importance sampling. The proposal has two forms of it, neural sampling of materials and neural path guiding. PRP-15 applies to both. The image stays unbiased when the method gives the exact density of its samples and can sample every direction from which light contributes.

PRP-34. Neural sampling of materials comes with the neural materials of `M3`. A network that was trained in advance chooses the directions, so the renderer imports it (PRP-21) and does not have to train it.

PRP-35. Path guiding has one interface with exchangeable methods. A method without a neural network comes first, as the baseline. Neural guiding, which learns during the render, follows once the renderer can train (`DEC-8`).

`DEC-34` calls for exchangeable methods of sample allocation, for adaptive sampling in two rounds, for an optional network that estimates the noise, and for neural Russian roulette and splitting. How the renderer provides them is a proposal. `docs/research/adaptive-sampling.md` (the research document) holds the published methods and results behind PRP-44 to PRP-47.

PRP-47. Sample allocation has one interface with exchangeable methods (PRP-48), and a render works in rounds. Before each round, the method reads these inputs:

- The film statistics of the finished rounds (COR-40).
- The channels of COR-22 that it asks for, such as the normals.
- The settings, among them the number of samples (COR-19) and the noise target.

It returns the number of samples that each pixel gets in the next round, or that the render is finished. It also states which rounds enter the image and with which weights, and whether it is unbiased. Uniform sampling is one method behind this interface, with a single round, and it is the default.

The attribute `soma.samples` counts passes for the whole image (COR-62), so the design has to say what it holds when the pixels differ. The channel `samples` already counts the samples of each pixel.

PRP-44. The first adaptive method takes a noise target from the user and renders in these steps:

1. The pilot round gives every pixel the same, fixed number of samples.
2. The method computes a noise map from the pilot round and smooths it over neighbouring pixels, because the estimate of a single pixel is rough (COR-80).
3. The noise map and the target give the number of samples of each pixel in the main round. It is rounded up to a power of two, because another number can give a larger error than a smaller power of two (COR-79). It is at least the size of the pilot round, and at most the number of samples in the settings.
4. The main round renders these samples with sequences that are independent of the pilot round, which have seeds of their own (COR-42).
5. The image is the result of the main round alone, or a mix of both rounds with a weight that is fixed before the render.

The two rounds avoid the bias that arises when the same samples form the image and decide when a pixel stops. If the pilot round misses a rare bright path, such as one of a caustic through glass, the pixel can get too few samples. It is then noisy, and not too dark on average. Section 4.2 of the research document gives the conditions for this.

This method therefore needs no row in the table of COR-57. The independence of its sequences has the limits that COR-79 states, so a test compares the mean of many images with that of uniform sampling.

The minimum of the main round is higher than the one sample that avoids the bias, because a smaller minimum leaves some pixels extremely noisy (Section 4.4 of the research document). The pilot round must not be too small either, because a map from one sample for each pixel was worse than uniform sampling in a published test (Section 5 of the research document).

A discarded pilot round costs time and does not improve the image, which matters most where the main round is short. No production renderer was found that documents this scheme, so its gain has to be measured.

Two other methods can come later behind the same interface. One uses several adaptive rounds and stays unbiased under the conditions of Section 4.2 of the research document. In the other, a pixel stops on its own samples, as in many production renderers. That adds bias, but it often gives the lower total error on a pixel with a rare event (Section 4.4 of the research document).

To save time, the path queue has to leave out the finished pixels, and the shaders need indirect dispatch (Section 8.2), because each dispatch now has the size of the film (COR-39).

The design chooses the number of pilot samples, the error measure, the default target, the filter, and the weight. It also says what happens when the settings allow fewer samples than the pilot round takes, and it settles these interactions:

- Channel `variance`: The noise estimate needs the four sequences of COR-80, which `DEC-37` allows in the pilot round even without this channel. The four sequences add noise to an image that contains their samples, and a discarded pilot round is not part of the image. The channel itself has to describe the final image, including a pilot round that is mixed in.
- Denoising: The denoiser (PRP-31) gets an image whose noise varies less between pixels.
- Regions: The smoothing reads neighbours, which a region render lacks at its edge, so a pixel there could differ from the same pixel in the whole image (COR-42). A pilot round that covers a margin around the region would prevent this.
- Reproducible images: The number of samples depends only on the pilot round and the settings, never on timing. A rounding difference between two GPUs or drivers can still change it, which affects comparisons with golden images.
- Progress: Until the main round has one sample in every pixel, a caller can see only the pilot round (PRP-7).

PRP-45. The noise estimator inside the method of PRP-44 is exchangeable. Smoothing the noise map is the first estimator, and the optional network of `DEC-34` is another. Neural adaptive sampling is then the same two rounds with this network.

The network is an estimator and not a method of its own, because `DEC-34` limits it to the noise estimate. The rounds and their independence stay as they are, so a wrong estimate costs time or leaves noise, and adds no bias. A comparison then changes one part only. A network that chooses the numbers of samples directly would be a method behind the interface of PRP-47.

The network is a small MLP, trained before the render and outside the renderer. For each pixel or small tile, it estimates the standard deviation from inputs such as these:

- The mean and the variance of the pilot round, and statistics of both over the neighbours.
- The albedo, normal, depth, and roughness.

A comparison outside the renderer comes first and needs no shader. On scenes that were left out of the training, and at equal render time including the pilot round and the network, it compares the network with these estimates:

- The variance of each pixel without smoothing.
- The variance smoothed over neighbours.
- The variance filtered with guide images.

If the network wins as clearly as `DEC-34` requires, it enters the renderer and uses the import of PRP-21 and the shared layer of PRP-20. Section 6.3 of the research document estimates its cost.

PRP-46. Russian roulette and splitting has one interface with exchangeable methods (PRP-48), separate from that of PRP-47. A method decides for each path whether it ends, continues, or splits, from an estimate of the light that the path still brings. The roulette of COR-47 only ends paths, and it uses only the weight that the path has so far.

A method without a neural network comes first, as the baseline: the adjoint-driven method or one of its successors. The neural method, which learns during the render, follows once the renderer can train (`DEC-8`). Section 6.2 of the research document names these methods. The published neural method also needs a hash grid that can be trained (PRP-20) and a denoiser during its training (PRP-31).

The image stays unbiased when every path that can still bring light continues with a probability above 0, and each copy has its weight divided by the expected number of copies. An error of the estimate then costs time or adds noise, and adds no bias.

Splitting creates paths, which the wavefront queues do not support yet. The design has to settle these points:

- Slots: The path data has one slot for each pixel (COR-40). Copies need more slots, and the design sets their number within the GPU memory. When no slot is free, dropping a copy would add bias. A decision that depends on the free slots would make the image depend on the order of the queue. The scaling of the published neural method (Section 6.2 of the research document) limits the number of paths on average only.
- Sums: Each slot now writes only its own data (COR-39). The light of all copies has to reach one pixel, in a way that does not depend on their order.
- Random numbers: Two copies of a path have the same pixel, sample index, and depth, so the number of the copy has to take part in the seeds (COR-42).
- Dispatch size: The number of live paths can exceed the number of pixels, which is the size of each dispatch now (COR-39).
- Sample count: All copies of one camera path count as one sample, because they are not independent (COR-80).

The user can switch each method off and return to COR-47, because the published neural method loses to plain path tracing in a simple scene (Section 6.2 of the research document).

### 5.4. Bias

The documentation states which features add bias (`DEC-2`). Radiance caches, denoisers, and the preview kernel do. A neural material or neural geometry approximates its original, even when the light transport around it is unbiased.

PRP-36. The path tracer stays the default kernel for final images. The EXR file names the kernel and each biased feature that was on, so a user can tell which images are biased.

### 5.5. Colour

`DEC-7` and `DEC-36` govern the choice between the spectral and the RGB colour build. Section 2 of `docs/design/rendering-core.md` defines the term colour build. The spectral build is the more accurate one and the noisier one.

PRP-16. The spectral build uses hero wavelength sampling, in which each path carries a few wavelengths chosen together. The path draws them at random from a continuous range (COR-28), so the renderer has no fixed set of wavelengths. The tests run on both builds, because a change tested on one can break the other.

PRP-50. OpenColorIO (`DEC-38`) is used through bindings to its official library [OPENCOLORIO]. The library generates no Slang code (Section 7 of `docs/research/studio-formats.md`), so the design chooses between converting colours on the CPU and translating the shader code that the library generates. The design also relates ACEScg, the working space of ACES, to the working space of COR-27.

### 5.6. Stylized Rendering

`DEC-17` calls for stylized rendering. How the renderer provides it is a proposal.

PRP-28. Toon shading is a mode beside realistic rendering, and it does not change physically based rendering.

It needs two things that a BSDF alone cannot give. One is shading that depends on the total light that reaches a point, such as a mapping of that light to a few flat colour bands. The other is outlines, drawn where depth, normal, or object identifier differs between neighbouring pixels or rays.

Early designs therefore allow for a shading stage that receives the lighting results. The outlines, like the outline view of PRP-12, can use the depth, normal, and object identifier channels of PRP-9. Users can write styles in Slang once materials are an extension point (`DEC-12`).

A stylized image is not an unbiased estimate of physical light transport, and the documentation says so (`DEC-2`).

### 5.7. Volumes

`DEC-27` calls for one volume core and for one interface to the volumes on it. What the interface contains is a proposal.

PRP-33. For a position, a volume gives the renderer its absorption, scattering, and emission in the colour type of `DEC-7`, and its phase function. The core reads a volume only through this interface, so a new kind of volume needs no change to the core.

The design of `M5` chooses the estimator of the core, and it states whether that estimator adds bias (`DEC-2`).

### 5.8. Preview Kernel

`DEC-28` calls for a fast, biased integrator for previews and for a neural radiance cache. How the renderer provides them is a proposal.

PRP-37. The preview kernel is a kernel of its own beside the path tracer and the debug kernel, and it shares the scene, the materials, and the lights with them. It comes with the viewer of `M7`, and the command-line tool can select it too.

The design of `M7` chooses how the preview kernel saves time. The candidates are fewer bounces, clamping of bright samples, reuse of samples between pixels and frames, a radiance cache, and a denoiser.

PRP-38. The first radiance cache uses no neural network and is for the preview kernel. A neural radiance cache follows once the renderer can train (`DEC-8`).

### 5.9. Cameras and Lenses

`DEC-30` calls for camera lens modelling. How the renderer provides it is a proposal.

PRP-39. The camera of `M1` is a pinhole camera, which has everything in focus. It takes its focal length, film size, and film shift from the USD file (SCN-19, COR-18). Lens modelling adds to it in this order:

1. A thin lens with a round opening, for depth of field.
2. Other shapes of the opening, such as a polygon.
3. Other projections: orthographic, fisheye, and panorama.
4. Lens defects that a formula describes, such as distortion and vignetting.
5. A compound lens, through whose glass elements the renderer traces each ray.

The thin lens comes first, because the scene model already holds its f-stop and focus distance (SCN-51). The f-stop changes only the blur, because USD has the separate attribute `exposure:fStop` for the brightness. The design of the thin lens has to say what a focus distance of 0 means, which is valid (SCN-53) and the default of USD.

The camera schema of USD has only the projections `perspective` and `orthographic`, and no input for the shape of the opening, for lens defects, or for glass elements. The design of each step that needs more has to choose how a file states it.

The design of the compound lens also needs a sampling method that aims at the opening, because many rays from the film miss it, and descriptions of lenses that the project may distribute.

PRP-40. A camera receives a film position, two random numbers for a point on the lens, and the wavelengths of the path. It returns these values, of which the `ICamera` of COR-36 has only the first:

- The ray, whose origin can differ from the position of the camera.
- A weight for each wavelength, which includes the density of the point on the lens.
- Whether the ray holds for the hero wavelength only, as after a compound lens with dispersion.

In that last case the path keeps only its hero wavelength (COR-31). The spectral build then shows the coloured fringes of the lens, with more colour noise in the whole image. The RGB build shows no fringes (`DEC-31`).

A ray that the lens blocks has the weight 0 and counts as a sample, or else the average over the other rays would remove the vignetting. The debug channels use the ray through the centre of the lens, so that each pixel still shows one object (PRP-10).

PRP-41. The cameras that users write (`DEC-30`) implement the interface of PRP-40. The thin lens and the other projections test it first. Light sampling never evaluates a camera, so the interface needs no `evaluate` and no `pdf`.

### 5.10. Media inside Refractive Materials

`DEC-33` calls for patterns inside glass, and later for gradients that bend light. How the renderer provides these two features is a proposal.

PRP-42. The first feature is a procedural volume inside glass, whose absorption or scattering varies with the position, such as the swirls in a marble. A user writes it in Slang behind the interface of PRP-33. The surface of the glass bounds the volume and refracts with a constant index of refraction. The current medium of TRN-15 tells the core which volume a path is in.

The light that is lost along a segment has no closed formula for an arbitrary function of the user. The estimator that the design of `M5` chooses (Section 5.7) therefore has to cover this case. If it needs an upper bound on the absorption and scattering, the design says how the user states the bound and what happens when it is too low.

A colour that the medium gives as RGB needs the conversion on the GPU of COR-35. Shadow rays stop at glass (TRN-17), so clouded glass lit by a small light is noisy.

PRP-43. The second feature is a gradient-index medium. A user implements an interface of its own, which gives the index of refraction at a position for each wavelength. The gradient of the index, which bends the ray, comes from the automatic differentiation of Slang.

The renderer follows the curve in short straight segments, whose error is a bias (`DEC-2`). With dispersion, each wavelength has its own curve, so a path keeps only its hero wavelength. TRN-5 and TRN-18 use one index for the whole material, so both need a new form.

A straight shadow ray does not reach the light that it aims at. Unless a method finds the bent path, only paths that meet a light by chance collect its light. A small light then gives much noise, and a distant light of angle 0 is never found. This feature therefore needs a research document on the known methods before its design document.

## 6. Materials and Slang Nodes

### 6.1. OpenPBR

PRP-17. The first material is a fixed OpenPBR BSDF with parameters and no graph. Soma Render has its own implementation of the lobes in Slang, over the colour type of `DEC-7`. Adobe's `openpbr-bsdf` [OPENPBR-BSDF], which implements OpenPBR 1.1.1 under Apache-2.0, cannot carry the wavelengths of PRP-16 without a fork (COR-44).

### 6.2. MaterialX Compiler

PRP-18. A compiler written in Rust translates MaterialX graphs to Slang. The official MaterialX library has had a Slang generator since version 1.39.5 [MATERIALX-LOG], but it targets rasterizers and does not generate the sampling function and the pdf that a path tracer needs for a material.

### 6.3. User Slang Nodes

`DEC-12` sets which parts of the renderer users can extend first. `DEC-27` adds volumes, and `DEC-30` adds cameras.

PRP-19. A user's Slang node lives in a node library, and a scene refers to it by name. The scene file does not carry the source, because UsdMtlx, the MaterialX plugin of OpenUSD, does not support custom nodes that a scene defines locally with source code [USDMTLX]. When no library provides a node, the renderer returns an error that names it, because a silent substitute would give a wrong image.

### 6.4. Image Textures

PRP-52. Tiled, mipmapped textures such as `.tx` files (`DEC-38`) are read through bindings to the official library OpenImageIO [OPENIMAGEIO]. The renderer finds the files of a UDIM texture from the token `<UDIM>` in its path.

## 7. Neural Primitives

`DEC-11` sets the order of the primitives, and `DEC-8` puts import before training.

PRP-20. All neural primitives share one Slang layer. It evaluates small MLPs with cooperative vectors, with cooperative matrices, and with plain Slang as the fallback on any device. It also holds the latent textures and the hash grids in which such models store learned features.

PRP-21. ONNX import covers a stated subset of operators, because the full set covers much more than small MLPs. It returns an error that names any other operator.

PRP-22. The primitives start from these published methods, and later work can replace them:

| Primitive | Starting point | Notes |
| --- | --- | --- |
| Neural materials | Zeltner et al. [ZELTNER2024] | Slang code under Apache-2.0 |
| Gaussian volumes | "Don't Splat your Gaussians" [CONDOR2025] | A kind of volume behind the interface of PRP-33. Code under MIT. Splats are imported through the USD schema `UsdVolParticleField3DGaussianSplat` |
| Neural SDFs | Methods such as NGLOD [TAKIKAWA2021] | Each step along a ray needs a safe bound [SHARP2022], or the ray can pass through the surface |

## 8. GPU Layer

### 8.1. Use of slang-rust

PRP-23. The renderer uses Vulkan through the backend `rhi` of the crate `slango`. A build of `slango` has either this backend or the backend `wgpu`, never both, and the backend `rhi` cannot show its output in a window yet.

Sections 8.1 and 8.2 describe slang-rust 1.0.0. Soma Render builds on these features:

- Compiling, reflection, linking, and specialization of Slang in the crate `slang-compiler`.
- Compute pipelines, ray tracing pipelines, and ray queries.
- Acceleration structures of triangles and of axis-aligned bounding boxes (AABBs).
- Cooperative vectors through the NVIDIA extension of Vulkan, in compute shaders only.
- Gradients of Slang functions, and the optimizer Adam.

PRP-24. The code of `M1` starts from slang-rust 1.0.0 and waits for no later release.

### 8.2. Missing Features

The safe GPU layer of slang-rust lacks these features:

- HDR, storage, mipmapped, and three-dimensional (3D) textures, and bindless access.
- Composing modules, and specialization with a type from an imported module. Both exist only in `slang-compiler`.
- Indirect dispatch, fences, timestamps, and native handles.
- Shader execution reordering, opacity micromaps, linear swept spheres, motion blur, and clusters.

COR-7 proposes how the renderer uses a user module without composing modules.

`docs/design/roadmap.md` lists the features that each milestone needs (`DEC-5`). An agent checks this section against slang-rust before it relies on it, because that project changes often.

## 9. Testing

PRP-25. The tests have these layers:

- Unit tests of the Rust code, which hosted continuous integration (CI) runs.
- Comparisons of the scene model with what C++ OpenUSD reads from the same file (PRP-5).
- Statistical tests of each sampling interface, which compare the results of `sample` with `pdf` (PRP-15).
- Golden images of small scenes, in both colour builds (PRP-16).

`DEC-22` says where and when the tests that need a GPU run.

## 10. Decisions of the Owner

These decisions bind every design document until the owner changes them. The owner made `DEC-1` to `DEC-16` on 2026-12-24, `DEC-17` to `DEC-24` on 2026-12-25, `DEC-25` and `DEC-26` on 2026-12-26, `DEC-27` to `DEC-35` on 2026-12-27, `DEC-36` and `DEC-37` on 2026-12-28, and `DEC-38` on 2026-12-29.

- `DEC-1`, licence: GPL-3.0-or-later. A dual-licensing regime will be considered in the future, in which a user could take a proprietary licence and so use NVIDIA DLSS and other proprietary plugins.
- `DEC-2`, unbiased rendering: the renderer advertises itself as capable of unbiased rendering, and the documentation states which features add bias. Some neural primitives may have to give up unbiasedness.
- `DEC-3`, first users: the first release serves graphics researchers.
- `DEC-4`, contributions: no outside code is accepted yet, because dual licensing needs the right to relicense every contribution. Issues and ideas are welcome.
- `DEC-5`, gaps in slang-rust: they are filled as Soma Render needs them, in slang-rust first.
- `DEC-6`, C++ libraries: further C++ libraries are allowed in the core when they save significant work. The Slang compiler and slang-rhi under slang-rust are already C++.
- `DEC-7`, colour: spectral or RGB, chosen at compile time (`DEC-36`) through Slang interfaces that abstract the colour type.
- `DEC-8`, neural models: imported first, with support for ONNX, and trained in the renderer later.
- `DEC-9`, debug kernel: an early milestone includes a simpler renderer without light transport that shows scene data, like the Info Channels kernel of Octane [OCTANE-INFO], plus something like the Workbench view of Blender. The structure of the Octane documentation is a model for how Soma Render is organized.
- `DEC-10`, Blender: integration comes in a later release and is as deep as possible, so early designs take it into account. Its route is open (`OPQ-5`).
- `DEC-11`, order of the neural primitives: neural materials first, then Gaussian volumes and neural SDFs, all early in the roadmap.
- `DEC-12`, extension points: textures and implicit geometry first, and materials and whole kernels once things are stable.
- `DEC-13`, first release: a command-line tool only, on Linux with NVIDIA GPUs over Vulkan. The Python bindings, the documented Rust library, and the interactive viewer follow in later releases.
- `DEC-14`, scene size: scenes must fit in GPU memory in the first releases.
- `DEC-15`, Octane parity: a long-term track, measured against Octane 2027.1 so that the target stays fixed. Section 5 of `docs/design/roadmap.md` lists its areas.
- `DEC-16`, milestones: `M1` is a thin end-to-end slice. Section 3 of `docs/design/roadmap.md` lists the approved milestones, their order, and their contents.
- `DEC-17`, stylized rendering: the renderer will support toon shading and, more generally, the look of animation. It need not be in the first release.
- `DEC-18`, animated sequences: the renderer will support rendering animated sequences, with frame ranges, motion blur, and results that do not flicker between frames. It need not be in the first release.
- `DEC-19`, crates: the renderer starts as three crates: the renderer library, the command-line tool, and the USD reader.
- `DEC-20`, dependency on slang-rust: Soma Render depends on releases of slang-rust on crates.io, starting with 1.0.0. A feature that fills a gap (`DEC-5`) therefore needs a slang-rust release before a milestone can use it. Such a feature needs no `unstable-` gate in slang-rust, because that project is not advertised and has almost no other users.
- `DEC-21`, licences of third-party code: dependencies and ported code have permissive licences, such as MIT or Apache-2.0. Code under the GPL is allowed only when it is exceptionally useful, and the owner approves each exception.
- `DEC-22`, GPU tests: the tests that need a GPU pass on the owner's machine before every merge, because the GitHub CI runners have no GPU.
- `DEC-23`, bindings crates: bindings to an external library, such as USD or MaterialX, always go in their own crate when other projects could use them. Publishing each such crate on crates.io is considered. It may have a permissive licence, such as MIT or Apache-2.0, by Rust convention.
- `DEC-24`, dome light: a basic dome light with an HDR image is part of `M1`.
- `DEC-25`, format libraries: for a file format, bindings to a mature, official library are preferred over an immature, unofficial Rust crate. For USD, the first reader uses the crate `openusd`, and a separate crate (`DEC-23`) with bindings to the C++ OpenUSD library of Pixar follows when the MaterialX work of `M2` starts. If the bindings work well, they may replace `openusd` completely.
- `DEC-26`, denoising: denoisers, including neural ones, are exchangeable behind one interface. A denoiser takes the finished image and guide images of the base colour, the normals, the depth, and the noise level, and returns a denoised image. The interface leaves room for neighbouring frames from the start, because denoising each frame alone can make an animation flicker (`DEC-18`). Denoising is off by default, the original image always stays in the EXR file, and data channels are never denoised (PRP-10). Open Image Denoise of Intel is the likely first denoiser, once its licence is checked against `DEC-21`. Sample sequences with less noise come before any denoiser, soon after the first path-traced image.
- `DEC-27`, glass and volumes: `M2` includes glass, with dispersion, and with absorption for coloured glass. `M5` starts with one shared volume core, on which fog, scattering inside objects, subsurface scattering, and Gaussian volumes build. `M5` also brings volumes from VDB files, procedural volumes written in Slang, and neural volumes to this core, behind one interface that researchers can implement. The candidates for reading VDB files are OpenVDB and NanoVDB, once their licences are checked against `DEC-21`.
- `DEC-28`, neural and biased features: neural importance sampling, neural denoising (`DEC-26`), and a neural radiance cache are wanted, and so is a faster, biased path tracing integrator for previews in the viewport. Their milestones are not decided.
- `DEC-29`, noise estimate: when the image has the channel `variance`, each pixel divides its samples among four sequences. Without the channel, only the pilot round of `DEC-37` may do so. An image with the channel has slightly more noise and differs from the one without it. In return, the estimate is right on average, which the usual formula for one sequence is not (COR-80).
- `DEC-30`, camera lenses: camera lens modelling is on the roadmap, for example different focal lengths and types of lens. Depth of field is part of `M2`. Users may write their own cameras in Slang, once the built-in ones have proven the interface.
- `DEC-31`, dispersion: chromatic dispersion is a feature of the spectral build only.
- `DEC-32`, thin materials: thin-walled glass, such as window panes, and thin films come after the first version of glass.
- `DEC-33`, media in glass: patterns inside glass are part of `M5`. Gradients that bend light come later.
- `DEC-34`, adaptive sampling: it is part of `M6`, to improve performance, with more samples for the noisier parts of an image. The methods that decide how many samples each pixel gets are ideally exchangeable, for example uniform, standard adaptive, and neural adaptive sampling. The first adaptive version has no neural network. Its pilot round measures the noise, and an independent main round then spends its samples where they are needed. After that, a small network that improves only the noise estimate of the pilot round is an optional experiment. It stays only if it clearly beats simple smoothing on scenes that it has not seen. Neural Russian roulette and splitting is planned as a separate feature.
- `DEC-35`, exchangeable methods: existing features are reworked for exchangeable methods, and an interface is built together with its second method. Section 6 of `docs/design/roadmap.md` lists the approved features, their milestones, and the features that stay as they are.
- `DEC-36`, choice of colour: the compile time in `DEC-7` is the time when Slang compiles the shaders, so one `soma` program offers both the spectral and the RGB build, and the caller chooses. Spectral is the default.
- `DEC-37`, pilot round: the pilot round of adaptive sampling (`DEC-34`) may use the four sequences of `DEC-29` when the image does not have the channel `variance`.
- `DEC-38`, studio pipeline: Soma Render should be a reasonable choice for a commercial studio. `M2` includes UDIM textures and tiled, mipmapped textures such as `.tx` files. `M4`, a new milestone after the first release, holds Alembic, OpenColorIO, Cryptomatte, the missing parts of USD (light linking, IES profiles, and camera exposure), motion blur, and a Hydra render delegate. Deep and multi-part EXR files, the formats FBX, glTF, OBJ, and STL, and delegates for Maya and Katana have no milestone yet. The owner has no Houdini licence for tests now.

## 11. Risks

| Label | Risk | Response |
| --- | --- | --- |
| `RSK-1` | Slang compile time can grow with the number of user nodes and materials | Measure it from the first milestone with user nodes. No solution is chosen |
| `RSK-2` | The API of slang-rust changes often | Keeping calls to `slango` in few places (COR-1). Under `DEC-20`, a change arrives only with a new release |
| `RSK-3` | The crate `openusd` is unproven, and SCN-32 lists its limits | The interface of PRP-4, the reference tests of PRP-5, the options for MaterialX files in SCN-32, and the bindings of `DEC-25` |
| `RSK-4` | Some features exist only as NVIDIA extensions, and linear swept spheres need an RTX 50 card. The development GPU is an RTX 4070 Laptop with 8 GB of memory, so it cannot test them | No milestone depends on linear swept spheres. Plain Slang is the fallback for neural inference (PRP-20) |
| `RSK-5` | Hosted CI cannot run hardware ray tracing, so it misses failures there | `DEC-22` |
| `RSK-6` | The licences of NVIDIA SDKs do not suit a GPL core | The core uses no such SDK. `DEC-1` keeps dual licensing possible |
| `RSK-7` | One GPL-only dependency or an outside contribution can block dual licensing | `DEC-4`, `DEC-21`, and PRP-29 |

The responses are proposals, except where they cite a `DEC` label.

PRP-29. When a component uses GPL code under an exception of `DEC-21`, its design document records the owner's approval and the effect on the dual licensing of `DEC-1`. The owner cannot relicense third-party code that is under the GPL alone.

PRP-30. A bindings crate with a permissive licence (`DEC-23`) does not depend on the GPL crates of the workspace, and takes no code from them unless the owner relicenses that code. Otherwise its users could not rely on the permissive licence alone. The crate has its own licence files and its own `license` field.

## 12. Open Questions

| Label | Question | Needed by |
| --- | --- | --- |
| `OPQ-3` | Which format does a node library use after `M1`, when it holds several files and nodes that declare their own inputs? COR-59 answers the question for `M1` only | `M2` |
| `OPQ-4` | Which USD schemas describe neural assets, other than Gaussian splats? | `M3` |
| `OPQ-5` | Which route does the Blender integration take: an add-on with a separate process, a library inside the Blender process, or Hydra, through the delegate of PRP-53? | `M8` |
| `OPQ-6` | What are the terms of a dual-licensing regime, and under which contribution terms would outside code be accepted? | The first proprietary plugin or outside contribution |
| `OPQ-7` | Do caustics from small, bright lights need a method of their own? A basic path tracer shows them with much noise, and it is unknown whether path guiding (PRP-35) is enough | `M6` |
| `OPQ-8` | Does the owner split `M5`, which has eight deliverables, into two milestones? | `M5` |
| `OPQ-9` | When does a Houdini licence for tests become available, and does Houdini Apprentice, the free edition, allow a third-party delegate (Section 9 of `docs/research/studio-formats.md`)? | `M4`, for the tests in Houdini (PRP-53) |
| `OPQ-10` | May a delegate under GPL-3.0-or-later load into a proprietary host such as Houdini, and does the owner grant an additional permission under section 7 of the GPL for that, or a second licence (`DEC-1`)? Third-party GPL code would limit the choice (PRP-29) | `M4`, before the delegate is offered for a proprietary host |

## 13. Security Considerations

PRP-27. Scene files, Alembic files, images, IES profiles, OpenColorIO configurations with their lookup tables, VDB files, and ONNX models can come from other people, so each reader treats its input as untrusted and returns an error for a malformed file. A user Slang node is code that runs on the GPU, and a user installs a node library only from a source that they trust. Under PRP-19, the renderer runs no Slang code that a scene file carries.

## 14. References

- [ALEMBIC] Alembic, <https://github.com/alembic/alembic>.
- [CONDOR2025] "Don't Splat your Gaussians", ACM Transactions on Graphics, 2025, <https://arxiv.org/abs/2405.15425>.
- [LAINE2013] Laine et al., "Megakernels Considered Harmful: Wavefront Path Tracing on GPUs", 2013, <https://research.nvidia.com/publication/2013-07_megakernels-considered-harmful-wavefront-path-tracing-gpus>.
- [LAYERSTACK] The crate `layerstack`, <https://github.com/forest-rs/layerstack>.
- [MATERIALX-LOG] MaterialX change log, <https://raw.githubusercontent.com/AcademySoftwareFoundation/MaterialX/main/CHANGELOG.md>.
- [OCTANE-INFO] Octane documentation, Info Channels kernel, <https://docs.otoy.com/standaloneSE/InfoChannelKernel.html>.
- [OCTANE-KERNELS] Octane documentation, render kernel types, <https://docs.otoy.com/standaloneSE/RenderKernelTypes.html>.
- [OPENCOLORIO] OpenColorIO, Academy Software Foundation, <https://github.com/AcademySoftwareFoundation/OpenColorIO>.
- [OPENIMAGEIO] OpenImageIO, Academy Software Foundation, <https://github.com/AcademySoftwareFoundation/OpenImageIO>.
- [OPENPBR] OpenPBR, Academy Software Foundation, <https://github.com/AcademySoftwareFoundation/OpenPBR>.
- [OPENPBR-BSDF] Adobe, `openpbr-bsdf`, <https://github.com/adobe/openpbr-bsdf>.
- [OPENUSD-RS] The crate `openusd`, <https://github.com/mxpv/openusd>.
- [ROOT2026] Root et al., "A Compilation Model for Divergent Parallel Workloads", arXiv preprint, November 2026, <https://arxiv.org/html/2611.22183>.
- [SHARP2022] Sharp and Jacobson, "Spelunking the Deep", 2022, <https://arxiv.org/html/2202.02444v1>.
- [TAKIKAWA2021] "Neural Geometric Level of Detail" (NGLOD), CVPR 2021, <https://arxiv.org/html/2101.10994>.
- [USDMTLX] OpenUSD documentation of UsdMtlx, <https://openusd.org/release/api/usd_mtlx_page_front.html>.
- [ZELTNER2024] Zeltner et al., "Real-Time Neural Appearance Models", SIGGRAPH 2024, <https://arxiv.org/html/2305.02678v2>, with code at <https://github.com/NVlabs/neuralappearance>.
