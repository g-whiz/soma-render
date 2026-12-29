# File Formats and Pipeline Interfaces in Studios

| Field | Value |
| --- | --- |
| Status | Living document |
| Date | 2026-12-29 |
| Applies to | The studio pipeline of `DEC-38` in `docs/design/architecture.md` |

## 1. Scope

This document records which file formats and pipeline interfaces production renderers and studios use, which libraries read them, and which hosts can test a Hydra render delegate without a commercial licence.

It recommends nothing. `docs/design/architecture.md` states what Soma Render does with these findings and owns the labels `DEC-n` and `PRP-n`.

## 2. Notation and Conventions

The terms of Section 2 of `docs/design/architecture.md` apply, with these additions:

- point cache: A file with the positions of the vertices of a mesh for each frame of an animation.
- lookup table (LUT): A table that maps input colours to output colours.
- VFX Reference Platform: A yearly list of library versions that applications for visual effects agree to use.
- farm manager: Software that distributes render jobs over many machines.

### 2.1. Basis

The sources were searched and read on 2026-12-29 through tools that summarize pages, so no wording was checked against the page itself. These marks state weaker evidence:

| Mark | Meaning |
| --- | --- |
| (e) | The claim was seen only in an excerpt of a search result |
| (inferred) | A conclusion of this document that no source states |

"Not found" means that the search found no public statement, which does not prove that the feature is absent.

### 2.2. What the Evidence Can Show

No source was found that states what keeps studios from adopting a renderer. The sources show what renderers and pipeline tools support, and not what studios demand, so any list of formats that a studio "requires" is an inference.

By that inference, these items are the minimum: USD, Alembic geometry, EXR files with AOVs and Cryptomatte, OpenColorIO with ACES, UDIM and mipmapped textures, MaterialX with OpenPBR, and OpenVDB. A studio also needs a connection to its host, which today is mostly a Hydra render delegate, and a command-line tool that a farm manager can run. Alembic is the least certain item, because a pipeline that uses only USD does not need it.

## 3. Production Renderers

The cells use these values:

| Value | Meaning |
| --- | --- |
| Core | The renderer itself reads or writes it |
| Yes | Supported, but the source does not say whether by the renderer or by the plugin of a host |
| Partial | Supported with limits |
| No | A source shows that it is absent |
| ? | Not found |

| | Arnold 7.5 | RenderMan 28 | V-Ray 7 | Karma (Houdini 22) | Redshift 2027.1 | Octane 2027.1 | Cycles (Blender 5.3) | MoonRay 2026.51 |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| USD | Core (e) | Yes | Yes | Core | Yes | Core | Through Hydra | Core |
| Alembic | Core | Core for one kind of Maya cache, otherwise through the host | Yes (e) | ? | Yes | Core | No, removed in 2025 | Not in its list of geometry |
| FBX, OBJ, or glTF | ? | ? | OBJ, through a converter (e) | ? | ? | Core, glTF in part (e) | ? | ? |
| Gaussian splats | Core | Yes | Yes | Partial | ? | Core | Yes | ? |
| OpenVDB | Core (e) | Yes | Yes | Yes | Yes | Core | Core | Core |
| MaterialX | Core | Yes | Inside USD | Yes | ? | Core | ? | In progress (e) |
| OSL | Core (e) | Yes | Partial on the GPU | ? | Yes (e) | Yes, for textures | Core | Proposed only |
| UDIM | Yes (e) | Yes | Yes (e) | Yes | Yes (e) | ? | ? | Yes (e) |
| IES | Yes (e) | Yes | Partial on the GPU | Yes | Yes (e) | Yes (e) | Core | ? |
| Cryptomatte | Core | Yes | Yes | Yes | Yes | Yes (e) | Core | Yes (e) |
| Deep EXR | Core | Yes | Yes (e) | Yes | Yes (e) | Yes (e) | ? | Yes (e) |
| Hydra delegate | Yes | Yes | Yes (e) | Part of Houdini | Yes | Yes (e) | Yes | Yes |

The rows for Cryptomatte and deep EXR concern output. Multi-part EXR output was found only for Karma (e). About two thirds of the release notes of Redshift were read, so the value "?" is weak in its column.

These are the sources of each column:

| Renderer | Sources |
| --- | --- |
| Arnold | [ARNOLD-7540], [ARNOLD-7520], [ARNOLD-SPLATS], [ARNOLD-KICK], [ARNOLD-USD] |
| RenderMan | [RENDERMAN-SPECS], [RENDERMAN-28], [RENDERMAN-ALEMBIC] for version 26, [RENDERMAN-DELEGATE] |
| V-Ray | [VRAY-FEATURES], [VRAY-VOLUME], [VRAY-MATERIALX], [VRAY-CRYPTOMATTE], [VRAY-PROXY] |
| Karma | [KARMA-22], [KARMA-XPU] |
| Redshift | [REDSHIFT-NOTES] |
| Octane | [OCTANE-GEOMETRY], [OCTANE-EXPORT], [OCTANE-MATERIALX], [OCTANE-DELEGATE] |
| Cycles | [CYCLES], [CYCLES-ALEMBIC], [CYCLES-SPLATS] |
| MoonRay | [MOONRAY-GEOMETRY], [MOONRAY-RELEASE] |

## 4. Geometry and Scene Formats

### 4.1. Alembic

Several pipeline tools use Alembic for baked animation. AYON uses it for point caches [AYON], Prism documents it for passing animation from Maya to lighting [PRISM], and the default configuration of Flow Production Tracking has a publish template for it [FLOW]. Studios therefore seem to use Alembic beside USD (inferred). No source measures how common this is.

The official library reads and writes meshes, subdivision surfaces, curves, points, cameras, transforms, lights, NURBS patches, and face sets [ALEMBIC-GEOM]. A file has one of two forms, Ogawa or the older HDF5. Support for HDF5 is an option of the library that is off by default [ALEMBIC-README]. No statement was found that HDF5 is deprecated.

OpenUSD has the plugin usdAbc, which reads Alembic files as USD layers. It is off by default [OPENUSD-BUILD]. It does not translate face sets, NURBS patches, or lights [USDABC]. Face sets often carry the assignment of materials to faces, so a scene read through usdAbc can lose it (inferred).

The export tool Ornatrix writes hair as curves to Alembic or USD [ORNATRIX]. Nothing was found that requires a renderer to read the hair caches of XGen or Yeti.

### 4.2. Other Formats

The FBX SDK of Autodesk has a licence that restricts redistribution, with conditional exceptions, in its version of 2020 [FBX-LICENCE]. The library ufbx reads FBX files without this SDK [UFBX]. The FBX importer that Blender uses by default since version 5.0 [BLENDER-50] is based on ufbx [BLENDER-45].

glTF 2.0 is an ISO standard [GLTF-ISO]. Its ratified material extensions cover clearcoat, transmission, volume, and dispersion [GLTF-EXTENSIONS]. KeyShot, a renderer for product visualization, imports OBJ, STL, FBX, Alembic, USD, and formats of computer-aided design [KEYSHOT-IMPORT].

OpenUSD has had the schema `UsdVolParticleField3DGaussianSplat` for Gaussian splats since version 26.03, and a converter from SPZ files since version 26.05 [OPENUSD-CHANGES]. PLY is also a common source of splats, without a formal specification of their properties [SPLAT-FORMATS].

## 5. Materials

MaterialX lists USD, Houdini, Maya, 3ds Max, Arnold, RenderMan, V-Ray, Octane, Unreal, and Omniverse as supporters [MATERIALX]. OpenPBR is one of its subprojects and combines the surface models of Autodesk and Adobe [OPENPBR-SPEC]. Redshift made OpenPBR the default for new materials in Houdini and Maya in version 2026.6 [REDSHIFT-NOTES].

The GPU path of OSL uses CUDA and OptiX, so it runs on NVIDIA GPUs only [OSL-INSTALL]. Arnold and V-Ray document limits of OSL on the GPU [ARNOLD-GPU] [VRAY-GPU].

## 6. Volumes, Images, and Textures

OpenVDB files are the common format for volumes, as Section 3 shows. NanoVDB, a form of the same data for the GPU, lives in the same repository and has a port to C99, GLSL, and HLSL [PNANOVDB]. No port to Slang was found. Cycles converts OpenVDB data to NanoVDB for the GPU (e) [CYCLES-VOLUME].

The tool `maketx` of OpenImageIO writes `.tx` files, with tiles of 64 by 64 pixels and mip levels [MAKETX]. Arnold creates such files automatically by default [ARNOLD-TX], and Karma recommends them [KARMA-TEXTURES].

USD names a UDIM texture with the token `<UDIM>` in the path. Up to ten tiles are allowed in the direction U, and the tile numbers run from 1001 to 1100 [USD-UDIM].

OpenEXR covers multi-part files, deep data, tiles, mip levels, and the lossy compression DWA [OPENEXR-INTRO].

Cryptomatte stores its masks as ordinary EXR channels with metadata [CRYPTOMATTE-META], so writing it needs no library of its own (inferred). Its README lists most production renderers and compositing applications [CRYPTOMATTE]. OpenEXR also specifies identifiers in deep images [OPENEXR-DEEPID], which could succeed Cryptomatte (inferred).

## 7. Colour, Lights, and Cameras

OpenColorIO converts colours as a configuration file describes. Configurations for ACES 2.0 have been built into the library since version 2.5.0 [OCIO-25]. The environment variable `OCIO` names the configuration, and the library can generate shader code in GLSL, HLSL, and MSL, but not in Slang [OCIO-TYPES]. It also reads LUT files, such as `.cube` and CLF [OCIO-GUIDE].

ACES 2.0 has shipped in Arnold 7.4.5.0 [ARNOLD-7450], in Nuke 17.0 [NUKE-17], in Redshift 2026.8 [REDSHIFT-NOTES], and in Blender 5.0 (e). It was not confirmed for RenderMan, V-Ray, Houdini, or Octane. ACES defines ACEScg as a working space for rendering and compositing [ACESCG].

USD has attributes for the features of this table:

| Feature | In USD |
| --- | --- |
| IES profiles | `inputs:shaping:ies:file`, with an angle scale and a switch that normalizes the profile [USD-SHAPING] |
| Light and shadow linking | Collections on the light, which name the objects that it lights and those that cast its shadows [USD-LIGHT] |
| Camera exposure | ISO, time, f-stop, and responsivity, since OpenUSD 25.05 [OPENUSD-2505] |

A camera in an Alembic file has its focal length in millimetres, and its aperture and film offsets in centimetres (e) [ALEMBIC-CONVENTIONS].

## 8. Pipeline Interfaces

### 8.1. Hydra and the VFX Reference Platform

The interface of Hydra changes. OpenUSD 26.08 deprecated several classes of the older Hydra 1.0 [OPENUSD-26111].

Hosts use different versions of OpenUSD. Houdini 22.0 has 26.05 [HOUDINI-PLATFORMS], and Cycles needs 25.11 or newer [CYCLES-BUILD]. A delegate is therefore probably a C++ plugin that is built for each host version (inferred). No official statement on binary compatibility was found, and no delegate with a core in Rust.

The delegates of the other renderers make Houdini Solaris the most likely first commercial host (inferred). The Hydra viewport of Maya is a technology preview [MAYA-HYDRA]. Katana also loads delegates [KATANA].

The VFX Reference Platform sets versions for libraries that a plugin shares with its host. It does not list OpenUSD, OSL, or MaterialX [VFXPLATFORM]. These are some of its versions:

| Component | 2026 | 2027 |
| --- | --- | --- |
| gcc | 14.2 | 14.2 |
| glibc | 2.28 | 2.34 |
| Imath | 3.2.x | 3.2.x |
| OpenEXR | 3.4.x | 3.5.x |
| OpenVDB | 13.x | 14.x |
| OpenColorIO | 2.5.x | 2.6.x |
| Alembic | 1.8.x | 1.8.x |
| oneTBB | 2022.x | 2023.x |

### 8.2. Farm Tools

Open Job Description, a format for render jobs, reads the progress of a job from printed lines such as `openjd_progress: <number>` [OPENJD].

A renderer on a farm needs frame ranges, an exit status other than 0 after a failure, and printed progress, and at first no plugin for a farm manager (inferred).

## 9. Hosts for Tests without a Commercial Licence

usdview, the viewer of OpenUSD, can load a delegate of another party through its file `plugInfo.json` (e) [KATANA-DELEGATES]. hdEmbree of Pixar is a minimal example of a delegate (e) [HDEMBREE].

Blender has the class `bpy.types.HydraRenderEngine`. An add-on derives a render engine from it and names the delegate in `bl_delegate_id` (e) [BLENDER-HYDRA] [BLENDER-HYDRA-ADDON].

Houdini Apprentice is the free edition of Houdini (e). Forum posts at SideFX conflict on whether it allows external renderers (e) [APPRENTICE-1] [APPRENTICE-2], and no current official statement was found.

## 10. Libraries

The code of the crates was not reviewed, and most of their licences were not checked. "Activity" is the latest release that was found. The versions of crates without a citation come from crates.io or lib.rs:

| Library | Licence | Language | Activity | State in Rust |
| --- | --- | --- | --- | --- |
| Alembic [ALEMBIC-NEWS] | BSD-3-Clause | C++ | 1.8.13, 2026-12 | No complete crate. `ogawa-rs` 0.4.0 of 2023 [OGAWA-RS] and `alembic_rust` are partial |
| OpenUSD [OPENUSD-26111] | Not checked | C++ | 26.11.1, 2026-10 | `openusd` 0.9.0 of 2026-11 is native Rust. `rust-usd` wraps the C++ library (e) |
| OpenEXR [OPENEXR-CHANGES] | BSD-3-Clause | C and C++ | 3.5.5, 2026-11 | `exr` 1.74.3 of 2026-11 has no deep data [EXRS]. The bindings `openexr` date from 2021 |
| OpenImageIO [OIIO-RELEASES] | Apache-2.0 | C++ | 3.2.3.0, 2026-12 | `oiio` 0.4.2 of 2026-12, a young crate [OIIO-RS] |
| OpenColorIO [OCIO-26] | BSD-3-Clause | C++ | 2.6.0, 2026-09 | `ocio-rs` 0.5.0 of 2026-11, by a third party [OCIO-RS] |
| MaterialX [MATERIALX] | Apache-2.0 | C++ | 1.39.6, 2026-12 | No official bindings, and young readers in Rust |
| OpenVDB and NanoVDB [OPENVDB] | Apache-2.0 | C++ | 14.0.0, 2026-10 | No maintained bindings. `vdb-rs` 0.6.0 of 2024 and `nanovdb-rs` 0.0.7 of 2026-08 are in Rust |
| ufbx [UFBX] | MIT or public domain | C | 0.25.0, 2026-12 | `ufbx` 0.11.8 of 2026-12, from the same project [UFBX-RS] |
| glTF [GLTF-ISO] | Open specification | None | ISO standard of 2022 | `gltf` 1.4.1 of 2024-05 [GLTF-RS] |

## 11. Open Questions and Unverified Claims

The sources conflict on these points:

- Whether a renderer needs Alembic itself. Arnold and Octane read it in the core, and Cycles removed it as unused [CYCLES-ALEMBIC].
- Whether MoonRay reads Alembic. Its home page names Alembic procedurals [MOONRAY-HOME], and its list of geometry has none [MOONRAY-GEOMETRY].
- Where the range of UDIM tiles ends. The current documentation of USD says 1100, and that of version 23.05 says 1099 (e) [USD-UDIM-2305].
- Whether the crate `exr` supports deep data. Its page on lib.rs mentions it [EXR-LIBRS], and its README says that it is not supported [EXRS].
- Whether Houdini Apprentice allows external renderers (Section 9).

The claims marked (e) and (inferred) are unverified. The support of RenderMan for Alembic comes from the documentation of version 26, and that of Redshift for OSL from notes of version 3.0.

These questions are open:

- What studios name as reasons against a renderer, as Section 2.2 explains.
- How common the exchange of Alembic files is today.
- Whether Redshift supports MaterialX.
- Whether the crates `oiio` and `ocio-rs` are good enough to depend on. That needs a review of their code and licences.
- Whether a delegate has to match the exact OpenUSD build of its host.
- Whether an FBX SDK agreement newer than that of 2020 exists.

## 12. References

The references to manuals and source files are undated, except where an entry gives a date, and describe their state on 2026-12-29. None was read in full. "Excerpt" means that the source was seen only in a search result.

- [ACESCG] ACES documentation, "ACEScg", <https://docs.acescentral.com/encodings/acescg/>.
- [ALEMBIC-CONVENTIONS] Alembic wiki, conventions and schema types, excerpt, <https://github.com/alembic/alembic/wiki/Alembic-Conventions-and-Schema-Types>.
- [ALEMBIC-GEOM] Alembic, directory `AbcGeom` of the source code, <https://api.github.com/repos/alembic/alembic/contents/lib/Alembic/AbcGeom>.
- [ALEMBIC-NEWS] Alembic, release notes, 2026-12-11, <https://raw.githubusercontent.com/alembic/alembic/master/NEWS.txt>, with the licence at <https://raw.githubusercontent.com/alembic/alembic/master/LICENSE.txt>.
- [ALEMBIC-README] Alembic, README, <https://raw.githubusercontent.com/alembic/alembic/master/README.txt>.
- [APPRENTICE-1] SideFX forum, post on Houdini Apprentice and external renderers, excerpt, <https://www.sidefx.com/forum/post/325794/>.
- [APPRENTICE-2] SideFX forum, thread on Houdini Apprentice and external renderers, excerpt, <https://sidefx.com/forum/topic/70623>.
- [ARNOLD-7450] Autodesk, Arnold 7.4.5.0 release notes, 2026-02-10, <https://help.autodesk.com/cloudhelp/ENU/AR-Core/files/ac-release-notes/ac-rn-7x/arnold_core_7450_html.html>.
- [ARNOLD-7520] Autodesk, Arnold 7.5.2.0 release notes, <https://help.autodesk.com/view/ARNOL/ENU/?guid=arnold_core_7520_html>.
- [ARNOLD-7540] Autodesk, Arnold 7.5.4.0 release notes, 2026-10-22, <https://help.autodesk.com/view/ARNOL/ENU/?guid=arnold_core_7540_html>.
- [ARNOLD-GPU] Autodesk, limits of Arnold GPU, <https://help.autodesk.com/cloudhelp/ENU/AR-Core/files/ac-rendering/ac-arnold-gpu/arnold_user_guide_ac_arnold_gpu_ac_features_limitations_html.html>.
- [ARNOLD-KICK] Autodesk, documentation of the Arnold command-line tool for Maya 2025, excerpt, <https://help.autodesk.com/view/MAYAUL/2025/ENU/?guid=arnold_for_maya_kick_am_Getting_Started_With_Kick_html>.
- [ARNOLD-SPLATS] Autodesk, Gaussian splats in Arnold 7.5.2.0, <https://help.autodesk.com/cloudhelp/ENU/AR-Core/files/ac-whats-new-cards/ac_wn_7520_gaussian_splats_html.html>.
- [ARNOLD-TX] Autodesk, textures in Arnold for Maya, <https://help.autodesk.com/cloudhelp/ENU/AR-Maya/files/am-Arnold_for_Maya_User_Guide/arnold_for_maya_textures_html.html>.
- [ARNOLD-USD] Autodesk, repository `arnold-usd`, <https://github.com/Autodesk/arnold-usd>.
- [AYON] AYON help, article on formats for products, <https://help.ayon.app/articles/6811988>.
- [BLENDER-45] Blender 4.5 release notes on import and export, <https://projects.blender.org/blender/blender-developer-docs/raw/branch/main/docs/release_notes/4.5/pipeline_assets_io.md>.
- [BLENDER-50] Blender 5.0 release notes on import and export, <https://projects.blender.org/blender/blender-developer-docs/raw/branch/main/docs/release_notes/5.0/pipeline_io.md>.
- [BLENDER-HYDRA] Blender, pull request on Hydra render engines, excerpt, <https://projects.blender.org/blender/blender/pulls/104712>.
- [BLENDER-HYDRA-ADDON] Blender add-ons, pull request on a Hydra add-on, excerpt, <https://projects.blender.org/blender/blender-addons/pulls/104597>.
- [CRYPTOMATTE] Psyop, Cryptomatte, <https://github.com/Psyop/Cryptomatte>.
- [CRYPTOMATTE-META] Documentation of a third-party Cryptomatte library on the metadata, <https://cryptomatte-api.readthedocs.io/en/latest/code-ref/metadata.html>.
- [CYCLES] Blender Cycles, repository, <https://github.com/blender/cycles>.
- [CYCLES-ALEMBIC] Blender, commit that removes the Alembic procedural of Cycles, 2025-09, <https://github.com/blender/blender/commit/6d25aad4>.
- [CYCLES-BUILD] Blender Cycles, build instructions, <https://raw.githubusercontent.com/blender/cycles/main/BUILDING.md>.
- [CYCLES-SPLATS] Blender 5.3 release notes on rendering, <https://projects.blender.org/blender/blender-developer-docs/raw/branch/main/docs/release_notes/5.3/rendering.md>.
- [CYCLES-VOLUME] Blender developer documentation on volumes, excerpt, <https://developer.blender.org/docs/features/objects/volume/>.
- [EXR-LIBRS] lib.rs, page of the crate `exr`, <https://lib.rs/crates/exr>.
- [EXRS] README of the crate `exr`, <https://raw.githubusercontent.com/johannesvollmer/exrs/master/README.md>.
- [FBX-LICENCE] Unity, third-party notices with the FBX SDK agreement of 2020, <https://github.com/Unity-Technologies/com.autodesk.fbx/blob/master/Third%20Party%20Notices.md>.
- [FLOW] Autodesk, default configuration of Flow Production Tracking, <https://raw.githubusercontent.com/shotgunsoftware/tk-config-default2/master/env/includes/settings/tk-multi-publish2.yml>.
- [GLTF-EXTENSIONS] Khronos Group, list of glTF extensions, <https://raw.githubusercontent.com/KhronosGroup/glTF/main/extensions/README.md>.
- [GLTF-ISO] Khronos Group, announcement of ISO/IEC 12113:2022, 2022-08-04, <https://www.khronos.org/news/press/khronos-gltf-2.0-released-as-an-iso-iec-international-standard>.
- [GLTF-RS] crates.io, crate `gltf`, <https://crates.io/api/v1/crates/gltf>.
- [HDEMBREE] Pixar, documentation of hdEmbree, excerpt, <https://graphics.pixar.com/usd/dev/api/hd_embree_page_front.html>.
- [HOUDINI-PLATFORMS] SideFX, platforms and libraries of Houdini 22, <https://www.sidefx.com/docs/houdini/news/22/platforms.html>.
- [KARMA-22] SideFX, Karma in Houdini 22, <https://www.sidefx.com/docs/houdini/news/22/karma.html>.
- [KARMA-TEXTURES] SideFX, Karma user guide on textures, <https://www.sidefx.com/docs/houdini/solaris/kug/textures.html>.
- [KARMA-XPU] SideFX, limits of Karma XPU, <https://www.sidefx.com/docs/houdini/solaris/karma_xpu.html>.
- [KATANA] Foundry, Katana user guide on Hydra render delegates, <https://learn.foundry.com/katana/Content/ug/using_hydra_viewer/hydra-render-delegates.html>.
- [KATANA-DELEGATES] Foundry, Katana 7.0 developer guide, installing Hydra render delegates, excerpt, <https://learn.foundry.com/katana/7.0/dev-guide/Plugins/HydraRenderDelegates/Installing.html>.
- [KEYSHOT-IMPORT] KeyShot Studio 2026 manual, "Import", <https://manuals.keyshot.com/kss2026/en-us/manual/import.html>.
- [MAKETX] OpenImageIO documentation, `maketx`, <https://openimageio.readthedocs.io/en/latest/maketx.html>.
- [MATERIALX] MaterialX, project site, <https://materialx.org/>.
- [MAYA-HYDRA] Autodesk, README of `maya-hydra`, <https://github.com/Autodesk/maya-hydra/blob/dev/README.md>.
- [MOONRAY-GEOMETRY] MoonRay documentation, geometry, <https://docs.openmoonray.org/user-reference/scene-objects/geometry/>.
- [MOONRAY-HOME] MoonRay documentation, home page, <https://docs.openmoonray.org/>.
- [MOONRAY-RELEASE] MoonRay 2026.51.0, 2026-12-18, <https://github.com/OpenMoonRay/openmoonray/releases/tag/v2026.51.0>.
- [NUKE-17] Foundry, Nuke 17.0v1 release notes, 2026-02-26, <https://learn.foundry.com/nuke/content/release_notes/17.0/nuke_17.0v1_releasenotes.html>.
- [OCIO-25] OpenColorIO 2.5 release notes, 2025-09, <https://opencolorio.readthedocs.io/en/latest/releases/ocio_2_5.html>.
- [OCIO-26] OpenColorIO 2.6 release notes, 2026-09, <https://opencolorio.readthedocs.io/en/latest/releases/ocio_2_6.html>.
- [OCIO-GUIDE] OpenColorIO documentation, "Using OCIO", <https://opencolorio.readthedocs.io/en/latest/guides/using_ocio/using_ocio.html>.
- [OCIO-RS] lib.rs, page of the crate `ocio-rs`, <https://lib.rs/crates/ocio-rs>.
- [OCIO-TYPES] OpenColorIO, `OpenColorTypes.h`, <https://raw.githubusercontent.com/AcademySoftwareFoundation/OpenColorIO/main/include/OpenColorIO/OpenColorTypes.h>.
- [OCTANE-DELEGATE] OTOY forum, post on the Hydra delegate, about November 2026, excerpt, <https://render.otoy.com/forum/viewtopic.php?p=444924>.
- [OCTANE-EXPORT] OTOY, manual of Octane Standalone Edition, import and export, <https://docs.otoy.com/standaloneSE/ImportingandExporting.html>.
- [OCTANE-GEOMETRY] OTOY, manual of Octane Standalone Edition, files and geometry, <https://docs.otoy.com/standaloneSE/WorkingwithFilesandGeometry.html>.
- [OCTANE-MATERIALX] OTOY, manual of Octane Standalone Edition, MaterialX, <https://docs.otoy.com/standaloneSE/MaterialX.html>.
- [OGAWA-RS] lib.rs, page of the crate `ogawa-rs`, <https://lib.rs/crates/ogawa-rs>.
- [OIIO-RELEASES] OpenImageIO, releases, <https://github.com/AcademySoftwareFoundation/OpenImageIO/releases>.
- [OIIO-RS] lib.rs, page of the crate `oiio`, <https://lib.rs/crates/oiio>.
- [OPENEXR-CHANGES] OpenEXR, change log, 2026-11-22, <https://raw.githubusercontent.com/AcademySoftwareFoundation/openexr/main/CHANGES.md>.
- [OPENEXR-DEEPID] OpenEXR, specification of deep identifiers, <https://openexr.com/en/latest/DeepIDsSpecification.html>.
- [OPENEXR-INTRO] OpenEXR, technical introduction, <https://openexr.com/en/latest/TechnicalIntroduction.html>.
- [OPENJD] Open Job Description, "How Jobs Are Run", <https://raw.githubusercontent.com/OpenJobDescription/openjd-specifications/mainline/wiki/How-Jobs-Are-Run.md>.
- [OPENPBR-SPEC] OpenPBR specification, version 1.1.2, 2026-10-28, <https://academysoftwarefoundation.github.io/OpenPBR/>, with its place under MaterialX stated at <https://github.com/AcademySoftwareFoundation/OpenPBR>.
- [OPENUSD-2505] OpenUSD 25.05, change log, 2025-04-28, <https://raw.githubusercontent.com/PixarAnimationStudios/OpenUSD/v25.05/CHANGELOG.md>.
- [OPENUSD-26111] OpenUSD 26.11.1, change log, 2026-10-21, <https://raw.githubusercontent.com/PixarAnimationStudios/OpenUSD/v26.11.1/CHANGELOG.md>.
- [OPENUSD-BUILD] OpenUSD, build instructions, <https://raw.githubusercontent.com/PixarAnimationStudios/OpenUSD/release/BUILDING.md>.
- [OPENUSD-CHANGES] OpenUSD, change log of the release branch, <https://raw.githubusercontent.com/PixarAnimationStudios/OpenUSD/release/CHANGELOG.md>.
- [OPENVDB] OpenVDB, latest release, 2026-10-29, <https://api.github.com/repos/AcademySoftwareFoundation/openvdb/releases/latest>.
- [ORNATRIX] Ephere, Ornatrix, supported render engines, <https://ephere.com/ornatrix/app/docs/1/Supported_Render_Engines.html>.
- [OSL-INSTALL] Open Shading Language, installation instructions, <https://raw.githubusercontent.com/AcademySoftwareFoundation/OpenShadingLanguage/main/INSTALL.md>.
- [PNANOVDB] NanoVDB, `PNanoVDB.h`, <https://github.com/AcademySoftwareFoundation/openvdb/blob/master/nanovdb/nanovdb/PNanoVDB.h>.
- [PRISM] Prism, Alembic workflow for Maya, <https://prism-pipeline.com/docs/latest/plugins/maya/alembic-workflow/>.
- [REDSHIFT-NOTES] Maxon, Redshift release notes, versions 2026.6 to 2027.1, <https://help.maxon.net/r3d/houdini/en-us/Content/html/Release+Notes+Latest.html.md>.
- [RENDERMAN-28] Pixar, RenderMan 28.0 release notes, 2026-12, <https://rmanwiki-28.pixar.com/space/REN28/1390242048/RenderMan+28.0>.
- [RENDERMAN-ALEMBIC] Pixar, RenderMan 26 for Maya, Alembic workflows, <https://rmanwiki-26.pixar.com/space/RFM26/21037380/Alembic+Workflows>.
- [RENDERMAN-DELEGATE] Digital Production, article on RenderMan 27.2, 2026-03-03, <https://digitalproduction.com/2026/03/03/renderman-27-2-adds-usd-and-xpu-updates/>.
- [RENDERMAN-SPECS] Pixar, RenderMan technical specifications, <https://renderman.pixar.com/tech-specs>.
- [SPLAT-FORMATS] PlayCanvas, formats of Gaussian splats, <https://developer.playcanvas.com/user-manual/gaussian-splatting/formats/>.
- [UFBX] ufbx, repository, <https://github.com/ufbx/ufbx>.
- [UFBX-RS] crates.io, crate `ufbx`, <https://crates.io/api/v1/crates/ufbx>.
- [USD-LIGHT] OpenUSD documentation, `UsdLuxLightAPI`, <https://openusd.org/release/api/class_usd_lux_light_a_p_i.html>.
- [USD-SHAPING] OpenUSD documentation, `UsdLuxShapingAPI`, <https://openusd.org/release/api/class_usd_lux_shaping_a_p_i.html>.
- [USD-UDIM] OpenUSD documentation, UsdPreviewSurface specification, <https://openusd.org/dev/spec_usdpreviewsurface.html>.
- [USD-UDIM-2305] OpenUSD 23.05 documentation, UsdPreviewSurface specification, excerpt, <https://openusd.org/23.05/spec_usdpreviewsurface.html>.
- [USDABC] OpenUSD documentation, Alembic plugin, <https://openusd.org/release/plugins_alembic.html>.
- [VFXPLATFORM] VFX Reference Platform, <https://vfxplatform.com/>.
- [VRAY-CRYPTOMATTE] Chaos, V-Ray for Houdini, Cryptomatte, <https://documentation.chaos.com/space/VRAYHOUDINI/113281126/V-Ray+Cryptomatte>.
- [VRAY-FEATURES] Chaos, V-Ray for Houdini, supported features, <https://documentation.chaos.com/space/VRAYHOUDINI/113279138/Supported+Features>.
- [VRAY-GPU] Chaos, V-Ray GPU, supported features, <https://documentation.chaos.com/space/VMAX/113586734/V-Ray+GPU+Supported+Features>.
- [VRAY-MATERIALX] Chaos, V-Ray for Houdini, MaterialX, <https://documentation.chaos.com/space/VRAYHOUDINI/113279844/MaterialX+Support>.
- [VRAY-PROXY] Chaos, V-Ray for Blender, proxies, excerpt, <https://documentation.chaos.com/space/VBLD/117637554/V-Ray+Proxy>.
- [VRAY-VOLUME] Chaos, V-Ray for 3ds Max, volume grids, <https://documentation.chaos.com/space/VMAX/113575437/VRayVolumeGrid>.
