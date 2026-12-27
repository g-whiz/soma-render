# Adaptive Sampling

| Field | Value |
| --- | --- |
| Status | Living document |
| Date | 2026-12-27 |
| Applies to | Adaptive sampling, and Russian roulette and splitting, in Section 5.3 of `docs/design/architecture.md` |

## 1. Scope

This document records how production renderers distribute their samples over the pixels, what is known about the bias of doing so, and which neural methods exist. It also covers small networks that make related choices during a render, among them neural Russian roulette and splitting.

It recommends nothing. `docs/design/architecture.md` states what Soma Render does with these findings and owns the labels `DEC-n` and `PRP-n`. `docs/design/rendering-core.md` owns the labels `COR-n`.

## 2. Notation and Conventions

The terms of Section 2 of `docs/design/architecture.md` and of `docs/design/rendering-core.md` apply, with these additions:

- threshold: The error below which a renderer stops sampling a pixel or an image. Each renderer measures the error in its own way, so the thresholds of two renderers cannot be compared.
- half buffer: An image accumulated from half of the samples. Its difference from the full image, or from the other half, indicates the noise.
- sample map: An image that holds the number of samples, or their density, for each pixel.
- CNN: Convolutional neural network. A U-Net is a CNN that works at several resolutions.
- network of $L \times W$: An MLP with $L$ hidden layers of $W$ values each.
- MAC: Multiply-accumulate operation, one multiplication and one addition.
- PSNR: Peak signal-to-noise ratio in decibels (dB). A higher value means a smaller error.
- relMSE, rMSE, and MrSE: Names of the cited papers for a relative mean squared error. A lower value means a smaller error. Each paper computes it in its own way, so values of two papers cannot be compared.
- DSSIM: A measure of the difference in structure between two images. A lower value means a smaller difference.
- RMSE: Root mean squared error, which contains both noise and bias.

### 2.1. Basis

The sources were searched and read on 2026-12-27. The papers with the basis "Paper" were read in their own text, and the page numbers are those of the cited file or publication. Everything else was read through tools that summarize a page, so no wording was checked against the page itself. The tables state the basis of each row, and the text names every basis other than paper, code, and page:

| Value | Meaning |
| --- | --- |
| Paper | The text of the paper, with its page |
| Code | Source code of the renderer |
| Page | A page of the vendor, or a page or abstract of the paper |
| Excerpt | Only a passage of the source in a search result. Section 7 lists these claims |
| Post | A forum post by staff of the vendor |
| Secondary | A statement of another party |
| Inferred | A conclusion of this document that no source states |

"Not found" means that the search found no public statement.

## 3. Production Renderers

### 3.1. Comparison

| Renderer | Open source | Error measure | Region of the decision | Schedule | Default threshold | Basis |
| --- | --- | --- | --- | --- | --- | --- |
| Blender Cycles [CYCLES-FILM] [CYCLES-INTEGRATOR] [CYCLES-SETTINGS] | Yes | Difference from a half buffer, divided by the brightness, or by its square root in a dark pixel | A pixel, and then its neighbours, which continue with it | A test every 16 samples after a minimum, which is 64 at the default threshold | 0.01, and 0.1 in the viewport | Code |
| DreamWorks MoonRay [MOONRAY-ERROR] [MOONRAY-TREE] [MOONRAY-SETTINGS] | Yes | Difference between two half buffers, divided by the square root of the luminance | Blocks that are split as the error falls, in several overlapping trees | A uniform stage, and then adaptive passes | 10.0, which the code divides by 10,000 | Code |
| Intel OSPRay [OSPRAY-VARIANCE] [OSPRAY-CHANGES] | Yes | Difference from a second buffer, divided by the square root of a brightness | A small block | A test every frame after a minimum number of frames | 0, which turns it off | Code |
| LuxCoreRender [LUXCORE-NOISE] [LUXCORE-SOBOL] | Yes | Change since an earlier image, divided by the square root of the brightness | A pixel, after a box filter | Clean pixels get fewer samples and never stop completely | Not looked up | Code |
| Pixar RenderMan 27 [RENDERMAN-OPTIONS] [RENDERMAN-NOTES] | No | Variance, or one of four other measures | A pixel | Between a minimum and a maximum. The minimum is the square root of the maximum by default | 0.05 | Page |
| Autodesk Arnold [ARNOLD] | No | Variation of the sample values, without a formula | Not found | Between a minimum and a maximum | 0.015 | Page |
| SideFX Karma [KARMA] | No | Variance between neighbouring pixels | A pixel with its adjacent pixels | After a minimum | Not found | Page |
| Chaos V-Ray [VRAY-SDK] [VRAY-COLOUR] | No | Noise as it appears after colour mapping, without a formula | Not found for the GPU | On the GPU, the threshold starts high and halves as pixels pass it (post of 2018 [VRAY-POST]) | 0.01 | Page and Post |
| Chaos Corona [CORONA-POST] | No | Not found | Not found | Uniform passes first, then a map that moves samples. A noise level for the whole image ends the render | Not found | Post |
| OTOY Octane [OCTANE-ADAPTIVE] | No | Relative noise, without a formula | A group of pixels, which stops when all of them pass | After a minimum | 0.02 | Page |
| Maxon Redshift [REDSHIFT] | No | Not found | Around a pixel | After a minimum, until the noise is low or a maximum is reached | 0.01 | Page |
| NVIDIA Iray [IRAY-MANUAL] | No | An estimate of convergence for each pixel | The whole image ends when enough pixels have converged | The estimate is updated from time to time | 95 percent of the pixels, at a quality of 1 | Page |
| NVIDIA Omniverse RTX [OMNIVERSE] | No | Normalized standard deviation, as its debug view shows it | A pixel | Until the threshold or the total number of samples | 0.001, and the feature is off | Page |
| Weta Manuka [MANUKA2018] | No | Standard error of the luminance, relative to the local mean | The footprint of the reconstruction filter, with statistics from circles of 1 to 32 pixels | A uniform pass of usually 32 paths, and then budgets that follow the distance of each pixel from the target, until every pixel reaches it | Set by the user | Paper, p. 1:13 |
| Disney Hyperion [HYPERION2018] | No | Difference between two half buffers | A blurred and clamped map of the variance | A total budget, divided anew after 16, 32, and 64 samples in a render of 128. The number of samples grows more slowly than the variance | A cautious value, which most pixels never reach | Paper, pp. 33:13 and 33:15 |

### 3.2. Common Properties

Most of these renderers apply a sequential stopping rule: they take a minimum number of samples, estimate the error, and stop a pixel once the error is below a threshold. Manuka and Hyperion instead divide a budget between passes. Where the test frequency is documented, the renderers test in batches and not after each sample.

Every formula that was found in source code weights the error by brightness. The code of Cycles and of MoonRay credits Dammertz et al., who divide the difference from a half buffer by the square root of the brightness (Section 2.1 of [DAMMERTZ2010]). They decide for blocks, because a test of single pixels stops too early (pp. 1 to 2 of [DAMMERTZ2010]). Many of the renderers also use neighbouring pixels, as a group, a block, a filter, or a spread of the decision.

No statement of a vendor about the bias of stopping was found, and the papers on Manuka and Hyperion have none. The paper on Arnold does not describe adaptive sampling of pixels [ARNOLD2018]. The documentation of Octane warns that the estimate has a large error at first and is too optimistic in dark areas [OCTANE-ADAPTIVE].

No production renderer was found that documents the scheme of Section 4.2.

### 3.3. Finished Pixels on the GPU

Cycles rejects a finished pixel when it generates the camera ray, so no path starts [CYCLES-CAMERA]. The host of OSPRay writes a compact list of the unfinished blocks and copies it to the device [OSPRAY-LIST]. No measurement that compares the two approaches was found.

## 4. Statistics of the Decision

### 4.1. Bias from Stopping

An image is biased when the samples that decide whether to continue also enter the image. Kirk and Arvo showed this for adaptive anti-aliasing in 1991 [KIRK1991], and pbrt repeats it (Further Reading of the chapter on sampling and reconstruction in [PBRT4]). Tamstorf and Jensen call their own adaptive method biased and estimate the bias from the samples [TAMSTORF1997].

A pixel whose samples miss a rare bright path looks clean and stops early, so the expected effect is an image that is too dark. This direction is inferred, and the experiment of Section 4.4 agrees with it. No measurement of the bias in a modern path tracer was found.

Two half buffers do not remove the bias when both enter the image and also drive the decision (inferred).

### 4.2. Two Rounds

Kirk and Arvo describe an alternative that is unbiased and can cost more [KIRK1991]. According to an excerpt, it uses a first set of samples only to choose the number of the others.

These conditions keep the mean of a pixel unbiased. They are inferred, the experiment of Section 4.4 agrees with them, and no rendering source that states them together was found:

- The second round uses random numbers that are independent of the first round.
- Every pixel gets at least one sample in the second round.
- The first round is discarded, or it enters with a weight that is fixed before the render. A weight computed from the actual numbers of samples depends on the first round and brings the bias back.

The same holds for more than two rounds, when every round meets the first two conditions and has a fixed weight (inferred).

### 4.3. Low-Discrepancy Sequences

The samples of one Sobol sequence are not independent, so the usual formula for the variance does not hold (COR-80). Owen estimates the error from independent randomizations of the sequence, and recommends at least 10 of them for a confidence interval of 95 percent [OWEN2025].

Cycles instead divides one sequence into two classes by bits of the sample index [CYCLES-PATTERN]. The two classes are not independent, so their difference indicates the noise and does not measure it exactly (inferred).

A variance computed from $K$ independent, normally distributed means has the relative standard error $\sqrt{2 / (K - 1)}$. This is about 140 percent for $K = 2$ and 80 percent for $K = 4$, so the estimate of a single pixel is rough.

Hyperion avoids the variance of single samples and uses two half buffers. One of its two reasons is that low-discrepancy samples are correlated (p. 33:15 of [HYPERION2018]).

COR-79 covers the numbers of samples at which a Sobol sequence works best.

### 4.4. Numerical Experiment

An experiment of 2026-12-27 simulated one pixel, whose value is always 0.1 plus 100 with the probability 0.01, so the true mean is 1.1. The random numbers were independent. The error measure was the standard error of the mean, computed from the sample variance and divided by the mean, and its target was 0.25.

- Stopping rule: The pixel takes the minimum number of samples and then doubles the total until the error is at most the target or the total is 1,024.
- Main round: A pilot of $n$ samples with the error $e$ gives $\lceil n \, (e / 0.25)^2 \rceil$ samples, raised to the stated minimum and limited to 1,024.
- Fixed weight: The result is 0.25 times the mean of the pilot plus 0.75 times the mean of the main round.
- Weight from the actual numbers: The result is the mean of all samples of both rounds.

The row with a main round of at least 64 comes from one million trials, and each other row from two million. The number of samples includes the pilot:

| Method | Bias | RMSE | Mean number of samples |
| --- | --- | --- | --- |
| Uniform sampling | -0.001 | 1.24 | 64 |
| Stops on its own samples, after at least 16 | -0.838 | 0.93 | 165 |
| Stops on its own samples, after at least 256 | -0.057 | 0.40 | 965 |
| Pilot of 16 with the fixed weight 0.25, main round of at least 1 | -0.003 | 6.90 | 52 |
| The same, with a main round of at least 64 | -0.001 | 1.08 | 106 |
| Pilot of 16, with a weight from the actual numbers, main round of at least 1 | -0.742 | 1.07 | 52 |

The bias of the methods with a fixed weight is zero within the statistical error. With a small minimum in the main round, they turn a dark pixel into an extremely noisy one. The biased methods often have the lower RMSE here.

The experiment covers one extreme, synthetic pixel, without a Sobol sequence or a filter over neighbours. Its values do not carry over to an image. The script is not part of the repository.

## 5. Neural Sample Maps

These methods choose where samples go with a neural network, except the last one, which reuses a denoiser:

| Method | Network | Trained with a denoiser | Samples per pixel | Time of the sampler | Reported result | Basis |
| --- | --- | --- | --- | --- | --- | --- |
| Kuznetsov et al. [DASR2018] | CNN with five encoder and five decoder units | Yes | 4 on average, of which the first is uniform and stays in the image | About 5 ms on a GTX 1080 Ti, without a stated resolution. A later paper measured 21.9 ms on an RTX 2080 Ti (secondary [SCARDIGLI2023]) | The error of 4 samples matches that of 6.12 with uniform sampling, on average over 60 images | Paper, pp. 3 to 7 |
| Vogels et al. [VOGELS2018] | CNN with six residual blocks, which predicts the error of the denoised image from the noisy and the denoised one | No, trained on its own | 16 uniform, and then the total doubles each round | Not found | Error relative to uniform sampling over 11 scenes, as DSSIM and MrSE. Best: 38 and 42 percent lower. Median: 12 and 20 percent lower. Worst: 3 percent higher and 12 percent lower | Paper, p. 7 and Fig. 19 |
| Hasselgren et al. [NTASD2020] | U-Net. The small variant has two levels of eight features (p. 1 of [NTASD-SUPPLEMENT]) | Yes, over several frames | 4 on average | 3 ms for the small variant at 1920 by 1080 on an RTX 2080 Ti, of 14 ms with the denoiser. 20 ms of 42 ms for the large one | rMSE 25 to 34 percent lower than with uniform sampling in three scenes, for the large variant. The small one loses 0.6 dB of PSNR | Paper, pp. 3 to 8 |
| Huo et al. [HUO2020] | A CNN, and a second network trained by reinforcement learning. They choose directions at the first hit, not pixels | With a reconstruction | Not found | Not found | Not found | Page |
| Salehi et al. [SALEHI2022] | Type not confirmed | Yes | Offline rendering, numbers not found | Not found | Not found | Page |
| Scardigli et al. [SCARDIGLI2023] | U-Net with 39 inputs, trained by reinforcement learning | Yes | 4 | 2.5 ms at 720 by 720 | 0.6 dB more PSNR than the strongest baseline, for the whole method | Page |
| Balint et al. [BALINT2026] | U-Net with 15 or 2.6 million parameters | Yes | 0.11 to 4 | Not found | About 0.8 dB more PSNR than the same method with uniform sampling, at 0.11, 0.25, and 4 samples per pixel. The small sampler loses 0.04 dB at 0.25 | Paper, pp. 10 to 14 |
| Firmino et al. [FIRMINO2023] | None of its own. The map follows the estimated variance of the output of an existing denoiser | No training | Rounds of 32 | 110 ms for a pass of the denoiser with the estimate, instead of 33 ms, at about 1280 by 720 on an RTX 3090 | The error of uniform sampling in about half of the time, on average after 30 seconds. The value was read from a figure | Paper, pp. 3 to 6 |

Every neural sample map over pixels whose network type was found uses a CNN. All gains in the table are for denoised images. No result was found for an image without a denoiser, so these gains say nothing about that case.

Kuznetsov et al. also tested a map from the variance of one sample per pixel, taken over blocks of 4 by 4 pixels. Its error was larger than that of uniform sampling (p. 6 of [DASR2018]).

Firmino et al. reject the difference between two denoised images as a guide for the samples (Fig. 2 of [FIRMINO2023]). This does not concern the half buffers of Section 3.1, which are not denoised.

Training such a map through a denoiser needs a gradient through whole numbers of samples. Balint et al. report that the approximation of Kuznetsov et al. succeeded in one of five training runs (p. 12 of [BALINT2026]). They compare their own method with it.

No commercial renderer was found that documents a neural sample map. RenderMan 27 names only statistical measures [RENDERMAN-OPTIONS]. Iray predicts the similarity to a converged image and was not found to distribute samples by it (secondary [IRAY-PREDICTION]). KeyShot 2025 focuses its samples together with denoising and does not document how [KEYSHOT].

## 6. Small Networks

### 6.1. Search for a Small Sampler

The search looked for a small MLP that predicts the number of samples, the variance, or the error of a pixel or a tile, and found none. This result does not prove that none exists, because the proceedings of the conferences EGSR, HPG, and I3D were searched and not read issue by issue.

Small MLPs that learn during a render make related choices along a path:

| Work | Choice | Network | Published time or result | Basis |
| --- | --- | --- | --- | --- |
| Neural radiance caching [MULLER2021] | The light at the point where a path ends | $5 \times 64$ | 1.59 ms for the queries of one frame at 1920 by 1080 on an RTX 3090. The authors report a small bias | Page |
| Neural parametric mixtures [DONG2023] | Directions, for path guiding | $3 \times 64$ with a grid | About 10 ms for each training batch at 1280 by 720 on an RTX 3070 | Page |
| Neural Russian roulette and splitting [NRRS2025] | Whether a path ends or splits | Two networks of $3 \times 32$ with a hash grid | Section 6.2 | Paper, p. 8 |

### 6.2. Russian Roulette and Splitting

Adjoint-driven Russian roulette and splitting decides from an estimate of the light that a path still brings, and it needs no neural network [VORBA2016]. Later methods without a network are EARS [EARS2022] and MARS [MARS2024].

Neural Russian roulette and splitting (NRRS) makes the decision with small MLPs that train during the render [NRRS2025]. It also needs a hash grid with eight levels that can be trained, and it applies a denoiser to the error estimate during most of the training (pp. 8 to 9). It scales its decisions so that the expected number of paths equals the number of pixels (p. 4). The authors state that the method is unbiased, without a proof or a measurement of the bias (p. 7).

The authors compare the methods on an RTX 3080 at 1280 by 720, and the Cornell Box at 750 by 750, with 60 seconds of rendering for each. The 60 seconds of training come on top for the learned methods (p. 9). NRRS+ and AID-NRRS+ are variants of the method. The values are relMSE in units of $10^{-3}$:

| Scene | Maximum path depth | Path tracing | EARS | NRRS+ | AID-NRRS+ | Source |
| --- | --- | --- | --- | --- | --- | --- |
| Bistro Interior | 10 | 4.488 | 3.099 | 1.303 | 1.299 | Table 1 |
| Bistro Interior | 6 | 2.747 | 2.328 | 1.111 | 1.272 | Table 2 |
| Cornell Box, a simple scene | 6 | 0.023 | 0.098 | 0.031 | 0.031 | Fig. 12 |

In the Cornell Box, the basic variant NRRS has an error of 0.092, four times that of path tracing.

The paper on Arnold advises users to take more camera samples and to keep the splitting factors at one (Section 4.1 of [ARNOLD2018]). It speaks of factors that the user sets, and it is an argument against expecting a gain from splitting in every scene.

### 6.3. Estimated Cost of a Small Network

This subsection is an estimate. No measurement was made, and none was found for this use.

An MLP of $L \times W$ with 16 inputs and one output takes $16 W + (L - 1) W^2 + W$ MACs for one evaluation. The estimate assumes one evaluation for each pixel, 16-bit floating-point numbers, cooperative vectors on a fast NVIDIA GPU, and a sustained rate of $15 \times 10^{12}$ MACs per second:

| Network | MACs per pixel | 1920 by 1080 | 3840 by 2160 |
| --- | --- | --- | --- |
| $2 \times 16$ | 528 | 0.07 ms | 0.29 ms |
| $2 \times 32$ | 1,568 | 0.22 ms | 0.87 ms |
| $3 \times 32$ | 2,592 | 0.36 ms | 1.4 ms |
| $3 \times 64$ | 9,280 | 1.3 ms | 5.1 ms |

The rate is a cautious value below two rates derived from published times: about $19 \times 10^{12}$ on an RTX 4090 (secondary [EVOLVE2026]) and about $27 \times 10^{12}$ on an RTX 3090 [MULLER2021]. Both derivations assume the number of inputs and one query for each pixel.

The times can be wrong by a factor of about 3. They leave out the work of computing the inputs, and a slower GPU takes longer. One evaluation for each tile of 8 by 8 pixels divides them by 64.

## 7. Open Questions and Unverified Claims

These claims rest on excerpts, secondary sources, or forum posts:

- The schedule of V-Ray on the GPU, which a post of 2018 describes for an older version, and the row of Corona.
- The content of the alternative of Kirk and Arvo in Section 4.2. Their abstract confirms only that it is unbiased and can cost more.
- The time of 21.9 ms for the sampler of Kuznetsov et al., in Section 5.
- What Iray does with its prediction, in Section 5.
- The rate derived from [EVOLVE2026] in Section 6.3.

These points were not confirmed in the sources that could be read:

- The network type and the results of Salehi et al., and the networks and results of Huo et al., of whom only the abstract was read.
- Whether RenderMan still involves neighbouring pixels. An excerpt of the paper of 2018 says that a pixel that fails the test also resets its neighbours [CHRISTENSEN2018]. The page of version 27 does not mention it.

These statements are conclusions of this document without a cited source: the direction of the bias and the remark on half buffers in Section 4.1, the conditions and the remark on more rounds in Section 4.2, the remark on the two classes and the figures for $K$ means in Section 4.3, and the estimate of Section 6.3.

These questions are open:

- How large the bias of stopping is in a modern path tracer, and whether it vanishes as the threshold falls. The third edition of pbrt says that the image does not converge to the correct result [PBRT3]. Glynn and Whitt show that stopping rules in simulation are valid in the limit of high precision [GLYNN1992], which concerns confidence intervals and not the mean.
- How much the scheme of Section 4.2 gains over uniform sampling, and over a sequential stopping rule.
- Whether an MLP estimates the noise of a pixel better than a filter over its neighbours. No comparison was found.
- How fast a small network runs with cooperative vectors on the GPU of a user.
- What the error formulas of the renderers without public source code are.

## 8. References

The references to manuals and source files are undated, except where an entry gives a date, and describe their state on 2026-12-27. An entry for a paper says how much of it was read.

- [ARNOLD] Autodesk, Arnold user guide, "Adaptive Sampling", <https://help.autodesk.com/view/ARNOL/ENU/?guid=arnold_user_guide_ac_render_settings_ac_adaptive_sampling_html>.
- [ARNOLD2018] Georgiev et al., "Arnold: A Brute-Force Production Path Tracer", ACM Transactions on Graphics, 2018, text read, <https://iliyan.com/publications/Arnold/Arnold_TOG2018.pdf>.
- [BALINT2026] Balint, Salaun, Seidel, and Myszkowski, "Forget Superresolution, Sample Adaptively (when Path Tracing)", ACM Transactions on Graphics 45(4), 2026, text of the preprint read, <https://arxiv.org/html/2602.08642v1>.
- [CHRISTENSEN2018] Christensen et al., paper on RenderMan, 2018, seen only in excerpts, <https://dl.acm.org/doi/fullHtml/10.1145/3182162>.
- [CORONA-POST] Chaos forum, post by staff on the adaptivity of Corona, 2026-02-28, <https://forums.chaos.com/t/adaptive-sampling-problem-5-passes/160471>.
- [CYCLES-CAMERA] Blender Cycles, `init_from_camera.h`, <https://projects.blender.org/blender/cycles/raw/branch/main/src/kernel/integrator/init_from_camera.h>.
- [CYCLES-FILM] Blender Cycles, `adaptive_sampling.h`, <https://raw.githubusercontent.com/blender/cycles/main/src/kernel/film/adaptive_sampling.h>.
- [CYCLES-INTEGRATOR] Blender Cycles, `integrator.cpp`, <https://raw.githubusercontent.com/blender/cycles/main/src/scene/integrator.cpp>.
- [CYCLES-PATTERN] Blender Cycles, `pattern.h`, <https://raw.githubusercontent.com/blender/cycles/main/src/kernel/sample/pattern.h>.
- [CYCLES-SETTINGS] Blender, `properties.py` of Cycles, <https://raw.githubusercontent.com/blender/blender/main/intern/cycles/blender/addon/properties.py>.
- [DAMMERTZ2010] Dammertz, Hanika, Keller, and Lensch, "A Hierarchical Automatic Stopping Condition for Monte Carlo Global Illumination", 2010, text read, <https://jo.dreggn.org/home/2009_stopping.pdf>.
- [DASR2018] Kuznetsov, Kalantari, and Ramamoorthi, "Deep Adaptive Sampling for Low Sample Count Rendering", Computer Graphics Forum 37(4), 2018, text read, <https://cseweb.ucsd.edu/~viscomp/projects/dasr/paper/EGSR18_Sampling_LoRes.pdf>.
- [DONG2023] Dong et al., "Neural Parametric Mixtures", SIGGRAPH 2023, page of the preprint read, <https://arxiv.org/html/2504.04315v1>.
- [EARS2022] Rath et al., code of "EARS: Efficiency-aware Russian roulette and splitting", 2022, <https://github.com/iRath96/ears>.
- [EVOLVE2026] Evolve, article on a benchmark of neural radiance caching, 2026-12-07, <https://www.evolvebenchmark.com/blog-posts/neural-radiance-caching-linear-algebra/>.
- [FIRMINO2023] Firmino, Frisvad, and Jensen, "Denoising-Aware Adaptive Sampling for Monte Carlo Ray Tracing", SIGGRAPH 2023, text read, <https://cseweb.ucsd.edu/~henrik/papers/daas.pdf>.
- [GLYNN1992] Glynn and Whitt, paper on sequential stopping rules in simulation, 1992, abstract read, <https://web.stanford.edu/~glynn/papers/1992/GW92a.html>.
- [HUO2020] Huo et al., "Adaptive Incident Radiance Field Sampling and Reconstruction Using Deep Reinforcement Learning", ACM Transactions on Graphics 39(1), 2020, abstract read, <https://history.siggraph.org/?p=104320>.
- [HYPERION2018] Burley et al., "The Design and Evolution of Disney's Hyperion Renderer", 2018, text read, <https://media.disneyanimation.com/uploads/production/publication_asset/177/asset/a.pdf>.
- [IRAY-MANUAL] NVIDIA Iray manual on progressive rendering, in the copy of migenius, <https://realityserver.com/migenius/doc/resources/general/iray/manual/concept/progressive_rendering_photoreal.html>.
- [IRAY-PREDICTION] migenius, article on RealityServer 6 and Iray 2020, 2020-08-12, <https://www.migenius.com/articles/realityserver6/>.
- [KARMA] SideFX, Karma user guide, "Sampling", Houdini 22.0, <https://www.sidefx.com/docs/houdini/solaris/kug/sampling.html>.
- [KEYSHOT] KeyShot Studio 2025 manual, "Denoise", <https://manuals.keyshot.com/kss2025/en-us/manual/photographic-image-style_denoise.html>.
- [KIRK1991] Kirk and Arvo, "Unbiased sampling techniques for image synthesis", July 1991, abstract read and the rest seen only in excerpts, <https://authors.library.caltech.edu/records/8sntk-73q87>.
- [LUXCORE-NOISE] LuxCoreRender, `filmnoiseestimation.cpp`, <https://raw.githubusercontent.com/LuxCoreRender/LuxCore/master/src/slg/film/noiseestimation/filmnoiseestimation.cpp>.
- [LUXCORE-SOBOL] LuxCoreRender, `sobol.cpp`, <https://raw.githubusercontent.com/LuxCoreRender/LuxCore/master/src/slg/samplers/sobol.cpp>.
- [MANUKA2018] Fascione et al., "Manuka: A batch-shading architecture for spectral path tracing in movie production", 2018, text read, <https://jo.dreggn.org/home/2018_manuka.pdf>.
- [MARS2024] Meyer et al., "MARS: Multi-sample Allocation through Russian Roulette and Splitting", 2024, <https://arxiv.org/html/2410.20429>.
- [MOONRAY-ERROR] DreamWorks MoonRay, `AdaptiveRegionTree.h`, <https://raw.githubusercontent.com/dreamworksanimation/moonray/main/lib/rendering/rndr/adaptive/AdaptiveRegionTree.h>.
- [MOONRAY-SETTINGS] DreamWorks MoonRay, `SceneVariables.cc`, <https://raw.githubusercontent.com/dreamworksanimation/scene_rdl2/main/lib/scene/rdl2/SceneVariables.cc>.
- [MOONRAY-TREE] DreamWorks MoonRay, `AdaptiveRegionTree.cc`, <https://raw.githubusercontent.com/dreamworksanimation/moonray/main/lib/rendering/rndr/adaptive/AdaptiveRegionTree.cc>.
- [MULLER2021] Muller et al., "Real-time Neural Radiance Caching for Path Tracing", 2021, page of the preprint read, <https://ar5iv.labs.arxiv.org/html/2106.12372>.
- [NRRS2025] Jin et al., "NRRS: Neural Russian Roulette and Splitting", October 2025, text of the preprint read, <https://arxiv.org/html/2510.07868v1>.
- [NTASD-SUPPLEMENT] Supplement of [NTASD2020], 2020, text read, <https://research.nvidia.com/sites/default/files/publications/supplemental.pdf>.
- [NTASD2020] Hasselgren, Munkberg, Salvi, Patney, and Lefohn, "Neural Temporal Adaptive Sampling and Denoising", Computer Graphics Forum 39(2), 2020, text read, <https://research.nvidia.com/sites/default/files/pubs/2020-05_Neural-Temporal-Adaptive/NTASAD_preprint.pdf>.
- [OCTANE-ADAPTIVE] OTOY, manual of Octane Standalone Edition, "Adaptive Sampling", <https://docs.otoy.com/standaloneSE/AdaptiveSampling.html>.
- [OMNIVERSE] NVIDIA, Omniverse RTX path tracer, 2026-12-23, <https://docs.omniverse.nvidia.com/materials-and-rendering/latest/rtx-renderer_pt.html>.
- [OSPRAY-CHANGES] Intel OSPRay, change log, <https://raw.githubusercontent.com/ospray/ospray/master/CHANGELOG.md>.
- [OSPRAY-LIST] Intel OSPRay, `SparseFB.cpp`, <https://raw.githubusercontent.com/ospray/ospray/master/modules/cpu/fb/SparseFB.cpp>.
- [OSPRAY-VARIANCE] Intel OSPRay, `Variance.ispc`, <https://raw.githubusercontent.com/ospray/ospray/master/modules/cpu/fb/frame_ops/Variance.ispc>.
- [OWEN2025] Owen, paper on error estimates for randomized quasi-Monte Carlo, version of 2025-07-15, page of the preprint read, <https://arxiv.org/html/2501.00150v3>.
- [PBRT3] Pharr, Jakob, and Humphreys, "Physically Based Rendering", third edition, online edition of 2018, chapter on sampling and reconstruction, Further Reading, <https://pbr-book.org/3ed-2018/Sampling_and_Reconstruction/Further_Reading>.
- [PBRT4] Pharr, Jakob, and Humphreys, "Physically Based Rendering", fourth edition, 2023, chapter on sampling and reconstruction, Further Reading, <https://pbr-book.org/4ed/Sampling_and_Reconstruction/Further_Reading>.
- [REDSHIFT] Maxon, Redshift help of 2027, "Unified Sampling", <https://help.maxon.net/c4d/2027/en-us/Content/_REDSHIFT_/html/Unified+Sampling.html.md>.
- [RENDERMAN-NOTES] Pixar, release notes of RenderMan 27.0, <https://rmanwiki-27.pixar.com/space/REN27/542238759/RenderMan+27.0>.
- [RENDERMAN-OPTIONS] Pixar, RenderMan 27, "Renderer Options", <https://rmanwiki-27.pixar.com/space/REN27/542237161/Renderer+Options>.
- [SALEHI2022] Salehi et al., "Deep Adaptive Sampling and Reconstruction Using Analytic Distributions", ACM Transactions on Graphics 41(6), 2022, project page read, <https://studios.disneyresearch.com/2022/11/30/deep-adaptive-sampling-and-reconstruction-using-analytic-distributions/>.
- [SCARDIGLI2023] Scardigli, Cavigelli, and Muller, "RL-based Stateful Neural Adaptive Sampling and Denoising for Real-Time Path Tracing", NeurIPS 2023, page of the preprint read, <https://arxiv.org/html/2310.03507v1>.
- [TAMSTORF1997] Tamstorf and Jensen, paper on adaptive sampling and bias estimation in path tracing, 1997, abstract read, <https://cseweb.ucsd.edu/~henrik/papers/adaptive_sampling/>.
- [VOGELS2018] Vogels et al., "Denoising with Kernel Prediction and Asymmetric Loss Functions", ACM Transactions on Graphics 37(4), 2018, text read, <https://www.jannovak.info/publications/KPAL/KPAL.pdf>.
- [VORBA2016] Vorba and Krivanek, "Adjoint-driven Russian Roulette and Splitting in Light Transport Simulation", 2016, project page, <https://cgg.mff.cuni.cz/~jaroslav/papers/2016-adrrs/>.
- [VRAY-COLOUR] Chaos, V-Ray for 3ds Max, page on colour mapping, at `https://documentation.chaos.com/space/VMAX/113575645/Color+Mapping`.
- [VRAY-POST] Chaos forum, post by staff on V-Ray Next GPU, 2018, <https://forums.chaos.com/forum/v-ray-for-3ds-max-forums/v-ray-for-3ds-max-general/1019206-gpu-next-limits-question>.
- [VRAY-SDK] Chaos, V-Ray application SDK, `SettingsImageSampler`, <https://docs.chaos.com/vray_app_sdk/doc/cpp/class_v_ray_1_1_plugins_1_1_settings_image_sampler.html>.
