# Octane Feature Inventory

| Field | Value |
| --- | --- |
| Status | Living document |
| Date | 2026-12-29 |
| Applies to | The Octane parity track of Section 5 of `docs/design/roadmap.md` |

## 1. Scope

This document lists the features of Octane in each area of the parity track that `DEC-15` defines, and proposes a treatment in Soma Render for each. The tables group related nodes and leave out most parameters and option names. Section 12 covers kernels and toon features, which are not areas of the track.

The target of the track is Octane 2027.1, but no manual labelled with that version was found. The main source is the current manual of the Standalone Edition [OCTANE-SE], which states no version. Many of its figure files carry the tag `SE_v2027`, and its copyright notice runs to 2026, so this document infers that it describes 2027.1.

Every treatment is a proposal that the owner has not decided, with five exceptions. `DEC-24` makes a dome light with a high dynamic range (HDR) image part of `M1`, and `DEC-27` and `DEC-38` set the milestones in the rows that cite them. `DEC-30` covers lens modelling, depth of field in `M2`, and cameras that users write, and `DEC-34` makes adaptive sampling part of `M6`. The inventory supports no claim about a degree of parity, because it is not known to be complete (Section 13).

`docs/design/architecture.md` owns the labels `DEC-n`, `PRP-n`, and `RSK-n`, `docs/design/scene-and-usd.md` owns `SCN-n`, and `docs/design/rendering-core.md` owns `COR-n`.

## 2. Notation and Conventions

The terms of Section 2 of `docs/design/architecture.md` apply, with these additions:

- OSL: Open Shading Language, in which users write shaders for Octane.
- Vectron: The name that Octane gives to geometry defined by an SDF.
- switch: An Octane node that selects one of its inputs by index.

### 2.1. Pages

The Page column names pages of [OCTANE-SE]. The address of a page is `https://docs.otoy.com/standaloneSE/`, the name in the column, and `.html`. The entry "by name" means that the page name is the item name without spaces. A name followed by a tag belongs to the manual that the tag cites.

### 2.2. Certainty

The Certainty column says where the item was found:

| Value | Meaning |
| --- | --- |
| Manual | On a page of [OCTANE-SE] |
| Launch page | On the page of the vendor about the 2027 release [OCTANE-2027], and not in [OCTANE-SE] |
| Plug-in | Only in the manual of an Octane plug-in, so its presence in the Standalone Edition is inferred |
| Manual of 2022 | Only in the older Standalone manual [OCTANE-2022] |
| Press | Only in the press or in a forum post that repeats release notes |
| Inferred | Only in a search summary, or derived from other facts |

All pages were read through a tool that summarizes them. The value "Manual" therefore means that the summary of the page contains the item, and no wording was checked against the page itself.

### 2.3. Treatments

| Treatment | Meaning |
| --- | --- |
| `M1` to `M8` | The milestone of `docs/design/roadmap.md` that would provide the item |
| Slang node | A function in a node library can provide the item, so the renderer needs no feature of its own for it. Textures become an extension point in `M1`, and implicit geometry in `M2` |
| Later | Part of the track, with no milestone yet |
| Left out | Not planned, for the reason given |

Most switches are left out, because the application that writes the scene, or a USD variant, can make the choice (Section 13). The tables name a switch only where the treatment differs.

## 3. Cameras

| Item | Description | Page | Certainty | Proposed treatment |
| --- | --- | --- | --- | --- |
| Thin Lens, perspective | The main camera, with a sensor width, a focal length, lens shift, and clipping depths | `ThinLens` | Manual | `M1`, as a pinhole camera (SCN-51) |
| Depth of field | Focus distance and aperture, with the shape and the edge of the blur | `ThinLens` | Manual | `M2`, with a round opening (`DEC-30`, PRP-39) |
| Thin Lens, orthographic | Parallel projection | `ThinLens` | Manual | Later (PRP-39). The reader of `M1` skips these cameras (SCN-37) |
| Panoramic | Spherical, cylindrical, and cube map projections for 360-degree images | `Panoramic` | Manual | Later (PRP-39) |
| Universal | One camera with thin lens, orthographic, fisheye, equirectangular, and cube map modes | `UniversalCamera` | Manual | Later, as separate camera models |
| Optical defects of the Universal camera | Distortion, aberrations, vignetting, and a lens with two focus distances | `UniversalCamera` | Manual | Later (PRP-39). The lens with two focus distances has no proposal yet |
| Aperture shapes | Circular, polygonal, and notched | `UniversalCamera` [OCTANE-C4D] | Plug-in | Later, after depth of field (PRP-39) |
| Fisheye projections | Stereographic, equidistant, equisolid, and orthographic | [OCTANE-FISHEYE] | Inferred | Later, with the fisheye camera |
| Cube map layouts | 6x1, 3x2, 2x3, and 1x6 | [OCTANE-CUBEMAP] | Inferred | Later, with the cube map camera |
| Realistic Lens | Simulates existing lenses, chosen from presets | `RealisticLensCamera` | Manual | Later for tracing rays through a compound lens (PRP-39). The presets are left out, because they are data of the vendor |
| Stereo | Two views in several output layouts, with the eye distance as a setting | `ThinLens` | Manual | Later |
| Motion blur | Shutter time and alignment, set for the animation and not for one camera | `BatchRenderingAnimations` | Manual | `M4` (`DEC-38`) |
| Polarizing filter | A filter on the Thin Lens, Universal, and Realistic Lens cameras, new in 2027.1 | `ThinLens`, `RealisticLensCamera`, [DP-2027] | Manual, and Press for the Universal camera and the version | Left out, because the colour types of `DEC-7` carry no polarization |
| Baking | Renders the surface of an object into its UV space | `BakingCamera` | Manual | Later |
| OSL Camera, OSL Baking Camera | A shader computes the camera rays | `OSLCamera`, `OSLBakingCamera` | Manual | Slang node, once cameras are an extension point (`DEC-30`, PRP-41) |
| Camera Switch | Holds several cameras for one render target | `CameraTypes` | Manual | `M1`, because a scene can hold several cameras (SCN-54) |

## 4. Lights

| Item | Description | Page | Certainty | Proposed treatment |
| --- | --- | --- | --- | --- |
| Quad Light, Sphere Light, Directional Light | A rectangle, a sphere, and a distant light | By name | Manual | `M1` (SCN-20) |
| Analytic Light, quad and sphere | The same shapes in mathematical form, with a spread angle | `AnalyticLight` | Manual | `M1` for the shapes, later for the spread angle |
| Analytic Light, disk and tube | Two more shapes | `AnalyticLight` | Manual | Later. The reader of `M1` skips disk and cylinder lights (SCN-37) |
| Black Body Emission | Emission set by a temperature in kelvins | `BlackBody` | Manual | `M1`, as the colour temperature of a light (SCN-21) |
| Mesh emitter | A mesh with an emissive material | `MeshEmitters` | Manual | `M1` without light sampling, so small emitters are noisy. `M6` samples each emissive triangle as a light |
| Texture Emission | Emission driven by a texture | `TextureEmission` | Manual | `M2`, through the emission input of a material graph |
| AI Light, AI Light 2.0 | Sampling of many lights. The second version is hierarchical and new in 2027.1 | `AILightAILight20` | Manual | `M6`, with a published method (Section 13) |
| Spotlight Distribution, IES profile | A cone, or a measured distribution of the emission | `SpotlightDistribution`, `IESLighting` | Manual | `M4` for the IES profile (`DEC-38`), later for the cone. The reader of `M1` ignores the shaping of lights (SCN-37) |
| Volumetric Spotlight | A spotlight with a visible cone and barn doors | `VolumetricSpotlight` | Manual | Later, after the volume core of `M5` |
| Light IDs, Light Pass Mask | Select which lights count for a render or for an object | `LightLinkingandLightExclusion`, `ObjectLayerNode` | Manual | `M4` for the choice by object, through the light linking of USD (`DEC-38`), later for the choice by render |
| Trace Sets | Rules that hide objects from chosen types of rays | `TraceSets` | Manual | Later |
| Toon Point, Toon Directional | Lights that affect toon materials only | `ToonLighting` | Manual | Later, with the toon features of Section 12 |

## 5. Environments

| Item | Description | Page | Certainty | Proposed treatment |
| --- | --- | --- | --- | --- |
| Texture Environment | Light from a colour or an HDR image around the scene | `TextureEnvironment` | Manual | `M1`, as the dome light (`DEC-24`, SCN-66) |
| Importance sampling of the image | Sends more samples to the bright parts of the image | `TextureEnvironment` | Manual | `M1` |
| Rotation of the image | Set through the transform of the spherical projection | `SphericalProjection` [OCTANE-BL] | Plug-in | `M1`, through the transform of the dome light (SCN-73) |
| Daylight Environment | A sun and a sky, with a choice of four sky models | `DaylightEnvironment` | Manual | Later, with a published sky model (Section 13). The model of the vendor is left out |
| Planetary Environment | A planet with an atmosphere, seen from a high altitude | `PlanetaryEnvrionment` (spelled so) | Manual | Later |
| Visible Environment | A second environment that only the camera, reflections, or refractions see | `TheVisibleEnvironment` | Manual | Later |
| Environment medium | Fog that fills the scene | `VolumeFogEffects` | Manual | `M5` (`DEC-27`) |
| Environment Visibility Cache | Improves the sampling of an HDR image in dim interiors, and uses more GPU memory | `EnvironmentVisibilityCache` | Manual | Later. Path guiding in `M6` addresses the same scenes |

## 6. AOVs

### 6.1. Render AOVs

| Item | Description | Page | Certainty | Proposed treatment |
| --- | --- | --- | --- | --- |
| Geometry and identifiers | Four kinds of normals, position, depth, UV, tangent, wireframe, ambient occlusion, and material and object identifiers | `InfoAOVs` | Manual | `M1`, as the debug channels and views of PRP-9 |
| Material parameters | Roughness, metalness, index of refraction, opacity, and filter colours | `InfoAOVs` | Manual | `M1` for those that PRP-9 lists, later for the filter colours of reflection, refraction, and transmission |
| Motion vector | The movement of a point between frames | `InfoAOVs` | Manual | Later (PRP-12) |
| Noise | The noise of each pixel | `AuxiliaryAOVs`, `OtherAuxiliaryAOVs` | Manual | `M1`, as the variance of PRP-11 |
| Light components | Diffuse, reflection, refraction, transmission, subsurface, emission, and environment, with direct and indirect parts for some | `BeautyAOVs` | Manual | Later |
| Light by light ID | All, direct, and indirect light of a chosen light | `LightingAOVs` | Manual | Later, with light IDs |
| Denoised components, denoise albedo, denoise normal | Denoised versions of the light components, and the inputs of a denoiser | `DenoisedAOVs`, `BeautyAOVs` | Manual | `M6` for the inputs of the denoiser, later for the components |
| Volumes | Colour, emission, mask, and depth of volumes | `BeautyAOVs` | Manual | Later, after the volume core of `M5` |
| Gaussian splat | Colour and information of splats | `BeautyAOVs`, `InfoAOVs` | Manual | `M5` |
| Cryptomatte | Masks for each object or material, with partial coverage of a pixel | `Cryptomatte1` | Manual | `M4` (`DEC-38`, PRP-51) |
| Alpha, shadow, irradiance, light direction | Further outputs for compositing | `AuxiliaryAOVs`, `OtherAuxiliaryAOVs` | Manual | Later |
| Post-processing outputs | Post processing and PostFX media | `AuxiliaryAOVs`, `OtherAuxiliaryAOVs` | Manual | Left out, with the effects of Section 6.2 |
| Render layers | Shadows and reflections of one layer on the rest of the scene, and the identifier and mask of a layer | `RenderLayerAOVs`, `InfoAOVs` | Manual | Later |
| Custom and global texture AOVs | Write the value of a texture to an AOV | `CustomAOVs` | Manual | Later. A Slang node has no way to write an AOV yet |
| Identifiers of Octane concepts | Baking group, light pass, and object layer | `InfoAOVs` | Manual | Later, each with its feature |
| AOV collections | Preset groups of AOVs | `AOVCollections` | Manual | Left out, because a scene can list its AOVs |

### 6.2. Compositing and Imaging

Octane has a compositor that stacks layers and effects after the render. Most of it is left out, because a compositing application does the same work on the HDR images that Soma Render writes.

| Item | Description | Page | Certainty | Proposed treatment |
| --- | --- | --- | --- | --- |
| Exposure, tone mapping, conversion for a display | Turn the HDR result into a displayable image | `ImagerSettings`, `Effects-Display` | Manual | `M7`, because the viewer needs them |
| OpenColorIO views and looks, lookup tables, response curves | Colour management and film looks | `ImagerSettings`, `Effects-Color` | Manual | `M4` for OpenColorIO with its views, looks, and lookup tables (`DEC-38`, PRP-50), later for the response curves |
| Light Mixer | Changes the strength of each light after the render | `LightMixer` | Manual | Later. It needs light by light ID |
| Layers, blending, masks, and colour and opacity effects | Combine and correct images | `OutputAOV`, `BlendingSettings`, `Effects-Color`, `Effects-Opacity` | Manual | Left out, for a compositing application |
| Bloom, glare, lens flare, vignetting, chromatic aberration, light beams, fog, blur, sharpening | Effects on the finished image | `Effects-PostProcessing`, `Post-Processing` | Manual | Left out, for a compositing application |
| Removal of hot pixels | Replaces isolated bright pixels | `Effects-Denoise`, `ImagerSettings` | Manual | Left out, because it changes the estimate and hides the errors that PRP-11 looks for |
| Snapshots | Save and load a state of the compositor | `Snapshots` | Manual | Left out, with the compositor |
| Legacy output nodes | Older versions of the output nodes | `Legacy` | Manual | Left out, because they are legacy |

The manual names no blend modes. The manual of 2022 lists 14 on the page `CompositeAOVOutputLayer` [OCTANE-2022], and a forum post that repeats plug-in release notes adds later ones [BLENDERARTISTS].

## 7. Denoising

| Item | Description | Page | Certainty | Proposed treatment |
| --- | --- | --- | --- | --- |
| Open Image Denoise | The denoiser of Intel | `OpenImageDenoise` | Manual | `M6`, as a candidate for the first denoiser. Its licence has to be checked against `DEC-21` |
| Octane AI Denoiser | The denoiser of the vendor | `SpectralAIDenoiser` | Manual | Left out, because it is proprietary |
| Real-time Denoiser | A denoiser for the real-time mode | `SpectralAIDenoiser` | Manual | Later, after the viewer of `M7` |
| DLSS Super Resolution | The upscaler of NVIDIA | `AIUp-Sampler` | Manual | Left out of the core, because of the licences of NVIDIA SDKs (`RSK-6`). Dual licensing (`DEC-1`) could permit a plug-in |
| FSR 3 | The upscaler of AMD, which Octane offers on NVIDIA GPUs only | `AIUp-Sampler` | Manual | Later. Its licence has to be checked against `DEC-21` |
| MetalFX | The upscaler of macOS | `AIUp-Sampler` | Manual | Left out while the renderer supports only Linux with NVIDIA (`DEC-13`) |
| Legacy AI Upsampler | An older upscaler of the vendor | `AIUp-Sampler` | Manual | Left out, because it is legacy and proprietary |
| Linear upscaling | The fallback when no other upscaler is available | `AIUp-Sampler` | Manual | `M7`, if the viewer renders below the size of its window |
| Neural real-time viewport | A real-time mode on top of a neural radiance cache, new in 2027.1 | [OCTANE-2027] | Launch page | Later, after the preview kernel of `M7` (PRP-37) and the neural radiance cache (PRP-38). A radiance cache adds bias (Section 5.4 of `docs/design/architecture.md`) |

## 8. Material Types

### 8.1. Materials and Layers

| Item | Description | Page | Certainty | Proposed treatment |
| --- | --- | --- | --- | --- |
| Diffuse, Glossy, Specular, Metallic, Universal | Matte, shiny, transparent, and metal surfaces, and one material that combines them | `DiffuseMaterial`, `GlossyMaterial`, `SpecularMaterial`, `MetallicMaterial`, `UniversalMaterial` | Manual | `M1` for opaque diffuse, glossy, and metal surfaces, through the parameters of OpenPBR (COR-44). `M2` for transparent ones (`DEC-27`). The nodes themselves are left out |
| OpenPBR Surface | Versions 1.1 and 1.2 of OpenPBR | `OpenPBRSurfaceMaterial` | Manual | `M1` for some parameters of 1.1 (PRP-17, COR-44), `M2` for transmission and `M5` for subsurface scattering (`DEC-27`), later for the rest and for 1.2 |
| Standard Surface | The surface model of Autodesk | `StandardSurface` | Manual | `M2`, as a MaterialX node |
| MaterialX Surface | The MaterialX nodes for scattering, emission, and volumes, with nodes to layer and mix them | `MaterialXSurfaceMaterial` | Manual | `M2`, for the nodes that the compiler supports |
| Mix, Composite, Layered, and the layer nodes | Combine materials by an amount, by masks, or in up to eight layers | `MixMaterial`, `CompositeMaterial`, `LayeredMaterial`, `MaterialLayers` | Manual | `M2`, through the mix and layer nodes of MaterialX |
| Choice of the bidirectional reflectance distribution function (BRDF) | Several models for the diffuse and the specular part, such as Oren-Nayar, Beckmann, GGX, and Ward | `BRDFModels1` | Manual | `M2` for those that MaterialX nodes provide. The others are left out until a user needs one |
| Retro-reflection | Light returns toward its source | `GlossyMaterial` | Manual | Later |
| Physical Optics | Diffraction, interference, and birefringence, new in 2027.1 | `PhysicalOpticsMaterial` | Manual | Later, in the spectral build |
| Hair | Scattering in strands | `HairMaterial` | Manual | Later, after the curves of `M4` |
| Toon | Flat colour bands and an outline | `ToonMaterial` | Manual | Later (Section 12) |
| Shadow Catcher | A surface that shows only the shadows on it | `ShadowCatcherMaterial` | Manual | Later |
| Clipping | Cuts one object with another during shading | `ClippingMaterial` | Manual | Later |
| Null | An invisible surface that holds a medium | `NullMaterial` | Manual | `M5`, as the boundary of a medium |
| Portal | Marks an opening through which light enters | `PortalMaterial` | Manual | Left out, because path guiding in `M6` finds such openings without marks |
| Round Edges | A bevel that exists only in the shading | `RoundEdges` | Manual | Later, because it traces rays during shading |

No page lists an OSL material, and the manual of 2022 says that OSL materials are not supported (`OctaneOslSupportedAndUnsupportedFeat` [OCTANE-2022]). Materials written in Slang (`DEC-12`) therefore have no known counterpart in Octane.

### 8.2. Media

| Item | Description | Page | Certainty | Proposed treatment |
| --- | --- | --- | --- | --- |
| Absorption, Scattering, Random Walk | Absorption and scattering inside an object | `AbsorptionMedium`, `ScatteringMedium`, `RandomWalkMedium` | Manual | `M2` for absorption in glass, `M5` for the rest (`DEC-27`) |
| Volume, Standard Volume | Shading of a VDB, with emission by temperature | `VolumeMediumVolumeGradient`, `StandardVolumeMedium` | Manual | `M5` (`DEC-27`). Its design decides whether a temperature can set the emission |
| Phase function | How a medium scatters light by direction | `MediumsMedia` | Manual | `M5`, as part of the interface of PRP-33 |

## 9. Textures

### 9.1. Images and Values

| Item | Description | Page | Certainty | Proposed treatment |
| --- | --- | --- | --- | --- |
| RGB, greyscale, and alpha images | An image with a colour space, a UV transform, and a border mode | `RGBImage`, `GreyscaleImage`, `AlphaImage` | Manual | `M2` |
| UV Tiles, Tile Grid Image | One texture from many image files | `UVTiles`, `TileGridImage` | Manual | `M2` for UDIM textures (`DEC-38`), later for other grids. The reader of `M1` leaves out such textures (SCN-37) |
| Animated images | A sequence of images over time | `AnimatedImageTextures` | Manual | Later, with animated sequences (`DEC-18`) |
| Baking Texture | Converts a procedural texture to an image | `BakingTexture` | Manual | Later |
| Constant colours and values | One colour or one number | `RGBRGBAColor`, `GreyscaleColor`, `Float` [OCTANE-C4D] | Manual, and Plug-in for `Float` | `M2` |
| Gaussian Spectrum | A colour given by a wavelength and a width | `GaussianSpectrum` | Manual | Slang node, useful in the spectral build |

### 9.2. Procedural Textures and Operators

| Item | Description | Page | Certainty | Proposed treatment |
| --- | --- | --- | --- | --- |
| Patterns | About 20 nodes, such as Checks, Stripes, Tile Patterns, Gradient Generator, and waves | By name, and `SawSineTriangleWave` | Manual | Slang node. `M2` covers those that MaterialX has |
| Effects and surfaces | Ten nodes, such as Flakes, Scratches, Woodgrain, Rain Bump, and CMYK Halftone | By name | Manual | Slang node |
| Marble, Mandelbulb, Volume Cloud | Nodes that the source groups with noise | By name | Manual | Slang node |
| Arithmetic | Addition, multiplication, mixing, clamping, comparison, and functions of one or two values | `AddTexture`, `UnaryMathOperation`, and similar names | Manual | `M2` |
| Colour, channels, and converters | Correction, inversion, gradient maps, colour spaces, and channel selection | By name | Manual | `M2` for those that MaterialX has, Slang node for the rest |
| Composite Texture | A stack of texture layers with blend modes and adjustments | `CompositeTexture` | Manual | `M2`, as a graph of separate nodes |
| Texture Switch | Selects a texture by index | `TextureSwitch` | Manual | Slang node |
| Ray Switch | Selects a texture by the type of the ray | `RaySwitch` | Manual | Later, because a node needs the type of the ray as an input |
| Capture to Custom AOV | Writes a texture value to an AOV | `CapturetoCustomAOV` | Manual | Later, with custom AOVs |
| Output AOV Parameter | A node that belongs to the compositor | `OutputAOVParameter` | Manual | Left out, with the compositor |
| Decal Texture, Volume to Texture | Read a decal or a volume as a texture | `DecalTexture`, `VolumetoTexture` | Manual | Later, with decals and volumes |
| OSL Texture | A texture that the user writes in OSL | `OSLTexture` | Manual | Slang node, from `M1` |

### 9.3. Textures from Geometry

| Item | Description | Page | Certainty | Proposed treatment |
| --- | --- | --- | --- | --- |
| Position, normal, tangents, and UV coordinates | Shading data as a texture | `Position`, `Normal`, `SurfaceTangentdPdu`, `SurfaceTangentdPdv` | Manual | `M2` |
| UV Coordinate nodes | Older nodes for UV coordinates | `UVCoordinateUVCoordinatewithTran` | Manual | Left out, because they are legacy |
| Vertex attributes | Named colours and values that a mesh stores | `ColorVertexAttribute`, `GreyscaleVertexAttribute` | Manual | `M2`. The reader of `M1` drops such primvars (SCN-58) |
| Falloff Map, Ray Direction, Relative Distance, Sample Position, Z Depth, Polygon Side | Values that depend on the view or the sample | By name | Manual | Slang node, when the renderer passes the value as an input |
| Instance and random colours | Values that vary by instance or by layer | `InstanceColor`, `InstanceRange`, `InstanceHighlight`, `RandomColorTexture`, `ObjectLayerColor` | Manual | Slang node, from the instance identifier. Object layers come later |
| Fields | Gradients by angle or by distance from a plane, a sphere, or an SDF object | `Fields` | Manual | Slang node, except the distance from an SDF object, which comes later |
| Dirt, Curvature | Darken crevices or mark edges | `DirtTexture`, `CurvatureTexture` | Manual | Later, because a texture that traces rays needs a new interface |
| W Coordinate | The position along a strand of hair | `WCoordinate` | Manual | Later, after the curves of `M4` |

### 9.4. Mapping and Displacement

| Item | Description | Page | Certainty | Proposed treatment |
| --- | --- | --- | --- | --- |
| Transforms and mesh UV | Move, rotate, scale, and tile the coordinates of a texture | By name | Manual | `M2` |
| Triplanar Map | Blends three projections by the normal | `TriplanarMap` | Manual | `M2` |
| Other projections | Box, cylindrical, spherical, perspective, MatCap, and others | By name, `Matcap`, and `SamplePostoUV` | Manual | Slang node |
| Chaos Texture | Hides the repetition of a tiled image | `ChaosTexture` | Manual | Slang node |
| OSL Projection, OSL Delayed UV | Projections that the user writes in OSL | `OSLProjectionNode`, `OSLDelayedUV` | Manual | Slang node |
| Texture and vertex displacement | Move the surface by a height or a vector map | `TextureDisplacement`, `VertexDisplacement`, `VertexDisplacementMixer` | Manual | Later. Vertex displacement also needs subdivision, which the reader of `M1` does not do (SCN-37) |

## 10. Noise

| Item | Description | Page | Certainty | Proposed treatment |
| --- | --- | --- | --- | --- |
| Types of the Noise node | Perlin, turbulence, circular (Worley), chips, and Voronoi | `NoiseTexture` [OCTANE-3DS] | Plug-in | `M2`, except chips, which is a Slang node |
| Types of Random Map | Perlin, unsigned Perlin, cell, and hash | `RandomMap` | Manual | `M2` |
| Fractal noise | FBM Noise, Fractal Noise, Turbulence, and Ridged Fractal | By name | Manual | `M2` |
| Further noise nodes | Cell Noise, FBM Flow Noise, Fractal Flow Noise, Rot Fractal, and Smooth Voronoi Contours | By name | Manual | `M2` for Cell Noise, Slang node for the rest |
| Cinema 4D Noise | A set of 31 types, whose names no Octane page lists | `Cinema4DNoise`, `Noise4D` [OCTANE-C4D] | Manual for the node, Plug-in for the count | Slang node for each type that a user needs, once its name and definition are known |

The help pages of Maxon for Redshift list 33 noise types [MAXON-NOISE]. They are probably the types of Cinema 4D Noise, but the count differs from 31, so this document does not copy the names.

## 11. Implicit Geometry

### 11.1. Vectron and Signed Distance Functions

| Item | Description | Page | Certainty | Proposed treatment |
| --- | --- | --- | --- | --- |
| Vectron (OSL) | A shape that the user writes in OSL | `VectronR` | Manual | Slang node, through the extension point of `M2` |
| Primitives | Box, capsule, cone, cylinder, prism, sphere, torus, and tube | `Box1`, others by name | Manual | `M2` |
| Combine operators | Union, subtraction, intersection, and five more: Ink, which changes only the material, Pull, Push, Avoid, and Repel | `CombineOperators` | Manual | `M2` for the first three, Slang node for the rest |
| Inset | Carves one shape into another | `Inset` [OCTANE-2022] | Manual of 2022 | Slang node |
| Shape and repeat operators | Clip, offset, mirror, displace, transform, and repeat in a line or a circle | `ShapeOperators`, `RepeatOperators` | Manual | Slang node |
| Volume SDF | Renders the surface of a level set in a VDB | `VolumeSDF` | Manual | Later |
| Mesh Volume SDF | Converts a mesh to an SDF | `MeshVolumeSDF` | Manual | Later |
| Bake SDF to Mesh | Converts an SDF to a mesh, new in 2027.1 | `BakeSDFtoMesh` | Manual | Later |

### 11.2. Volumes and Other Geometry

Of this geometry, the roadmap has an area for volumes only. The rest is listed here because the source groups it with implicit geometry.

| Item | Description | Page | Certainty | Proposed treatment |
| --- | --- | --- | --- | --- |
| Volume, Unit Volume, Mesh Volume | A VDB, a uniform box of fog, and a mesh converted to a volume | By name | Manual | `M5` for a VDB and a box of fog (`DEC-27`), later for converting a mesh |
| Gaussian Splat | Splats from PLY and SPZ files | `GaussianSplat` | Manual | `M5`, from USD. The two file formats come later |
| Mesh, group, placement, and reference | Scene assembly | By name | Manual | `M1`, through USD and the scene model |
| Scatter | Instances from a list of matrices | `Scatter` | Manual | `M1`, as USD point instancers (SCN-55) |
| Scatter on Surface, Scatter in Volume | Generate instances by rules | `ScatteronSurface`, `ScatterinVolume` | Manual | Left out, because the application that writes the scene can generate them |
| Hair and fur | Strands from Alembic files | `HairandFur` | Manual | `M4` for the strands, as curves from Alembic files (`DEC-38`, PRP-49), later for a hair material |
| Geometric Primitive, Plane | Built-in shapes, and an infinite plane | `GeometricPrimitive`, `Plane` | Manual | Later. The reader of `M1` skips USD shapes (SCN-37) |
| Meshlets | Loads detailed geometry in small clusters | `Meshlets` | Manual | Later. Scenes fit in GPU memory at first (`DEC-14`), and slang-rust lacks clusters |
| Decal | An image placed on geometry | `DecalGeometry` | Manual | Later |
| Joint | A node for scene assembly, with little documentation | `Joint` | Manual | Later, once its function is known |

## 12. Kernels and Toon Features

`DEC-15` does not make kernels an area of the parity track. This table shows how those of Octane relate to the plans of Soma Render:

| Item | Description | Page | Certainty | Relation to Soma Render (proposal) |
| --- | --- | --- | --- | --- |
| Info Channels | Shows one data channel | `InfoChannelKernel` | Manual | The debug kernel of `M1` (`DEC-9`) |
| Path Tracing | Full light transport | `PathTracingKernel` | Manual | The path tracer of `M1` |
| Direct Lighting | A fast preview that adds bias | `DirectLightingKernel` | Manual | The preview kernel of `M7` has the same purpose (PRP-37), and the solid view of PRP-9 covers part of its use |
| PMC, Photon Tracing | Two methods for caustics | `PMCKernel`, `PhotonTracingKernel` | Manual | Later, as whole kernels once they are an extension point (`DEC-12`) |
| Adaptive sampling | Stops sampling pixels whose noise is low | `AdaptiveSampling` | Manual | `M6` (`DEC-34`), with a different method first (PRP-44) |
| Neural Radiance Cache | A network that learns indirect light during the render | `NeuralRadianceCache` | Manual | Later (`DEC-28`), after training in the renderer (PRP-38). It adds bias |

`DEC-17` calls for toon shading and the look of animation, and PRP-28 proposes how the renderer provides them. Octane has few features of this kind and no toon kernel:

| Item | Description | Page | Certainty | Proposed treatment |
| --- | --- | --- | --- | --- |
| Toon Material | Colour ramps for the diffuse and the specular part, and an outline with a colour and a thickness | `ToonMaterial` | Manual | Later |
| Toon Ramp | The colour bands and how they blend | `ToonRamp` | Manual | Later |
| Toon Shadow Ambient | A kernel setting for the colour of toon shadows | `DirectLightingKernel` | Manual | Later |
| Toon edge rendering | Moved to the 2028 release cycle | [OCTANE-2027] | Launch page | Not part of the 2027.1 target. PRP-28 plans outlines of its own |

Outlines in Octane belong to one toon material. No outline pass for the whole scene was found, so the outlines of PRP-28 go beyond what this inventory found.

## 13. Open Questions and Unverified Claims

These points are open:

- Whether [OCTANE-SE] describes 2027.1 exactly. Section 1 gives the evidence.
- Which nodes the release notes of 2027.1 name that the manual lacks. The release thread [OCTANE-NOTES] refused access, so its content is unknown.
- Whether the inventory is complete. The manual showed no table of contents, and pages were found by following links. The main lists of textures form unbroken chains of links, and other areas can have gaps.
- What the shapes of Geometric Primitive, the types of Cinema 4D Noise, the current blend modes, and the operators of the Comparison node are called in the Standalone Edition.
- Which seven light types the page `LightTypes` counts. It names only the two toon lights. The five others are probably the analytic, quad, sphere, and directional lights and the volumetric spotlight.
- How many types the Noise node has. Its page says four in one place and five in another, and the plug-in manual lists five.
- Which version of DLSS Octane 2027.1 uses. The manual says 4 on the page `AIUp-Sampler`, and press reports say 4.5 [IRENDERING] [RADIANCEFIELDS]. One of them ties 4.5 to the real-time mode, so both numbers can be right.
- Whether the upscalers apply to final images. The launch page says that they do [OCTANE-2027], and a press report limits those of other vendors to the viewport [IRENDERING].
- What the settings and limits of the neural real-time viewport are. Only the launch page and the press describe it.
- What several nodes do in detail, because their pages list few or no parameters. Examples are Volume SDF, Portal, Joint, and the toon lights.

These claims have no cited source and rest on the judgement of the author:

- The application that writes the scene, or a USD variant, can replace the switches of Octane.
- Published methods exist for sampling many lights and for sky models. This document names none.
- The parameters of OpenPBR cover the common uses of the five materials in the first row of Section 8.1.
- MaterialX has nodes for Standard Surface and for the rows of Sections 8 to 10 that name `M2`. The design document of the MaterialX compiler has to check each node.
- Path guiding helps in the scenes for which Octane has portals and the Environment Visibility Cache. No test in Soma Render supports this yet.
- The denoiser and the older upscaler of the vendor are proprietary, and so is its sky model. No licence was looked up.

## 14. References

None of these sources was read in full. Section 2.2 says how they were read, except where an entry says otherwise. The manuals are undated, except where an entry gives a date.

- [BLENDERARTISTS] Blender Artists forum, repost of the plug-in release notes of 2024-09-09, <https://blenderartists.org/t/octanerender-blender-4-2-plugin-version-2024-1-29-15-stable-released/1135337?page=89>.
- [DP-2027] Digital Production, article on OctaneRender 2027.1 and the 2028 roadmap, 2026-12-02, <https://digitalproduction.com/2026/12/02/octanerender-2027-1-release-octane-2028-roadmap/>.
- [IRENDERING] iRendering, article on Octane 2027.1 for Cinema 4D, about November 2026, <https://irendering.net/octane-2027-1-cinema-4d/>.
- [MAXON-NOISE] Maxon, Redshift help, "Maxon Noise", undated, <https://help.maxon.net/r3d/houdini/en-us/Content/html/Maxon+Noise.html>.
- [OCTANE-2022] OTOY, Standalone manual of 2022, published in February 2023. Its pages are at `https://docs.otoy.com/StandaloneH_STA/StandaloneSTA/`, the page name, and `.htm`.
- [OCTANE-2027] OTOY, launch page of Octane 2027, 2026-11-26, <https://home.otoy.com/octane2027/>.
- [OCTANE-3DS] OTOY, manual of the 3ds Max plug-in. Its pages are at `https://docs.otoy.com/3dsmax/`, the page name, and `.html`.
- [OCTANE-BL] OTOY, manual of the Blender plug-in. Its pages are at `https://docs.otoy.com/blender/`, the page name, and `.html`.
- [OCTANE-C4D] OTOY, manual of the Cinema 4D plug-in. Its pages are at `https://docs.otoy.com/cinema4d/`, the page name, and `.html`.
- [OCTANE-CUBEMAP] OTOY forum, thread on version 2020.1, seen only in a search summary, <https://render.otoy.com/forum/viewtopic.php?f=15&t=74586>.
- [OCTANE-FISHEYE] OTOY help centre, "Fisheye and Panoramic Projection", seen only in a search summary, <https://help.otoy.com/hc/en-us/articles/26510040631835-Fisheye-and-Panoramic-Projection>.
- [OCTANE-NOTES] OTOY forum, release thread of 2027.1, not read because the server refused access, <https://render.otoy.com/forum/viewtopic.php?t=85940>.
- [OCTANE-SE] OTOY, manual of Octane Standalone Edition, copyright 2014 to 2026. Its pages are at `https://docs.otoy.com/standaloneSE/`, the page name, and `.html`.
- [RADIANCEFIELDS] Radiance Fields, article on OctaneRender 2027.1 Beta 1, <https://radiancefields.com/octanerender-2027-1-beta-1-speeds-up-gaussian-splats>.
