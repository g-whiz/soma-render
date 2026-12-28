# Transmission Design

| Field | Value |
| --- | --- |
| Status | Living document |
| Date | 2026-12-28 |
| Applies to | The transmission of OpenPBR in the path tracing kernel: refraction, dispersion, and absorption |

## 1. Scope

This document specifies how the path tracer renders glass: the translucent base of OpenPBR 1.1.2 [OPENPBR112] with refraction, dispersion, and absorption. `DEC-27` asks for these three, and `DEC-2` asks for unbiased rendering.

`docs/design/rendering-core.md` owns the path tracer, the colour types, the other lobes, and the labels `COR-n`. This document states only what glass adds to it or changes in it.

A paragraph labelled `TRN-n` is a proposal that the owner has not decided. The unlabelled text and the tables of Sections 3 to 11 are part of these proposals. Only what a cited `DEC` label states is decided. Section 12 lists the open questions, labelled `TRQ-n`.

Scattering inside glass, thin-walled glass, priorities for nested glass, anisotropic roughness, and special methods for caustics are out of scope.

## 2. Terminology

This document adds these terms to those of `docs/design/rendering-core.md`:

- interface: The boundary between the outside and the inside of a material, which reflects one part of the light and refracts the rest.
- front, back: The sides of a surface, as COR-16 defines them. For glass, the front is outside and the back is inside.
- interior: The space behind the front of a transmissive surface.
- current medium: The material whose interior the path is in, or none.
- critical angle: The angle beyond which a denser material reflects all light at its boundary, which is called total internal reflection.
- closed mesh: A mesh without boundary edges whose front faces outward everywhere.

These symbols hold in the whole document. The subscript $j$ or $k$ is the index of a wavelength of the path, as in COR-29:

- $\omega_o$, $\omega_i$: The outgoing and the incoming direction, both of length 1 and both pointing away from the surface, in the frame of the shading normal.
- $\mu_o$, $\mu_i$: Their components along that normal. $\mu_o$ is always positive (COR-17). $\mu_i$ is positive for a reflection and negative for a transmission.
- $\eta$, $\eta'$: The index of refraction before and after `specular_weight` acts on it (COR-76). $\eta'_d$ is $\eta'$ at 587.6 nm.
- $\varepsilon$: The signed reflection term of COR-76, from which $\eta'$ and the Fresnel term follow. $\varepsilon_j$ and $\varepsilon_d$ are its values at $\lambda_j$ and at 587.6 nm. It is 0 or more, because the index is at least 1.
- $n_o$, $n_i$: The index of refraction on the side of $\omega_o$ and on the side of $\omega_i$.
- $\nu$: The index on the far side of the surface divided by the index on the side of $\omega_o$.
- $m$: The normal of a microfacet, with a positive component along the shading normal.
- $c_o$, $c_t$: The cosines $\omega_o \cdot m$ and $\lvert \omega_i \cdot m \rvert$, the second for a refracted direction.
- $\alpha$: The microfacet width of COR-44.
- $W$, $B$: `transmission_weight` and `base_metalness`.
- $T_j$, $\kappa_j$: `transmission_color` and `specular_color`.

## 3. Material Inputs

TRN-1. The path tracer reads these OpenPBR inputs, in addition to those of COR-43. A value outside the range gives the `InvalidValue` error of COR-43:

| Input | Range | Use |
| --- | --- | --- |
| `transmission_weight` | 0 to 1 | The share $W$ of glass in the dielectric base (TRN-9) |
| `transmission_color` | 0 to 1 for each component | The colour that white light has after the length `transmission_depth` (TRN-16), or a tint when that length is 0 (TRN-6) |
| `transmission_depth` | 0 or more | The length for `transmission_color` (TRN-3) |
| `transmission_dispersion_scale` | 0 to 1 | The strength of the dispersion (TRN-12) |
| `transmission_dispersion_abbe_number` | Above 0 | The Abbe number (TRN-12) |

These inputs are constants, so a connection to another node stays an `UnsupportedMaterial` error. `transmission_color` becomes a spectrum as a reflectance does (COR-33).

TRN-2. A `transmission_scatter` above 0 and a `geometry_thin_walled` that is true stay `UnsupportedMaterial` errors when they have an effect. This is the rule of COR-43 for an input that the renderer does not support. A warning would let a milky material render as clear glass.

These conditions join the table of ignored inputs of COR-43:

| Definition | Condition | Ignored inputs |
| --- | --- | --- |
| OpenPBR | `transmission_depth` is 0 | `transmission_scatter`, `transmission_scatter_anisotropy` |
| OpenPBR | `transmission_scatter` is 0 | `transmission_scatter_anisotropy` |
| OpenPBR | `transmission_dispersion_scale` is 0 | `transmission_dispersion_abbe_number` |

`UsdPreviewSurface` has no input for transmission, and an `opacity` below 1 stays an error.

TRN-3. OpenPBR 1.1.2 gives `transmission_depth` in centimetres unless metadata of the file says otherwise [OPENPBR112]. The scene model holds a value without a unit, so the renderer always reads centimetres. With `metres_per_unit` of `SceneMetadata`, which holds `metersPerUnit` of USD, the length in scene units is:

$$d = \frac{0.01 \cdot \mathtt{transmission\_depth}}{\mathtt{metres\_per\_unit}}$$

The renderer computes $d$ in `f64`. A positive depth whose $d$ is not a normal number in `f32` is an `InvalidValue` error. A GPU can round a subnormal number to 0, and 0 has a meaning of its own.

$d$ is a length in the world. An instance that is scaled up by 2 therefore absorbs more light than the original, as a larger piece of the same glass does.

## 4. Interface

### 4.1. Index of Refraction

TRN-4. `specular_weight` changes the index as COR-76 defines, and the changed index $\eta'$ gives both the Fresnel term and the direction of the refracted light. OpenPBR 1.1.2 says the same [OPENPBR112]. The draft of version 1.2 separates the two [OPENPBR-DEV], so the type `Interface` of `glass.slang` computes both from one $\varepsilon$, and a later change starts there.

At the limit $\varepsilon = 1$ of COR-76, $\eta'$ is infinite, and the interface reflects all light from both sides and refracts none.

The formulas of TRN-5 and TRN-6 would divide 0 by 0 or infinity by infinity there. The shader therefore tests each wavelength for this case first, and sets $F = 1$ and the value and the density of the refraction to 0. TRN-11 gives the rule for the compensation lobe.

TRN-5. The surface alone decides the ratio $\nu$. A ray that hits the front has $\nu = \eta'$, and a ray that hits the back has $\nu = 1 / \eta'$. The current medium has no part in it.

Each surface then conserves energy and is reciprocal on its own. The index outside every material is 1, as OpenPBR assumes. A surface inside another glass also behaves as if it were surrounded by air, until priorities give the index of its surroundings (TRN-15).

The Fresnel term $F(c_o, \nu)$ is that of COR-76, with $-\varepsilon$ in place of $\varepsilon$ on the back, because $(1 / \eta' - 1) / (1 / \eta' + 1) = -\varepsilon$. The refracted direction for a microfacet is:

$$c_t = \sqrt{1 - \frac{1 - c_o^2}{\nu^2}}, \quad \omega_i = -\frac{\omega_o}{\nu} + \left(\frac{c_o}{\nu} - c_t\right) m$$

When the value under the root is not positive, $F$ is 1 and no refracted direction exists. The microfacet decides this, not the shading normal.

### 4.2. Rough Interface

TRN-6. The reflection is the specular lobe of COR-44. It has the tint $\kappa_j$ on the front only, because `specular_color` tints only light that arrives from outside [OPENPBR112].

The refraction uses the same distribution $D$ of normals. From the refracted direction above, $\omega_o + \nu \omega_i = (c_o - \nu c_t) \, m$, so a pair of directions determines the microfacet:

$$m = \pm \frac{\omega_o + \nu \, \omega_i}{\lvert \omega_o + \nu \, \omega_i \rvert}, \quad m_z > 0$$

The value and the density are 0 unless $\omega_o \cdot m > 0$ and $\omega_i \cdot m < 0$. A small change of $\omega_i$ changes $\nu \omega_i$ by $\nu$ times as much, and only its part perpendicular to $m$ turns the normal. The two solid angles therefore have the ratio:

$$\frac{d\omega_m}{d\omega_i} = \frac{\nu^2 \, c_t}{(\nu c_t - c_o)^2}, \quad \nu c_t - c_o = \frac{\nu^2 - 1}{\nu c_t + c_o}$$

The shader computes the difference in the second form, with $\nu^2 - 1$ from $\varepsilon$ and not from $\nu$:

$$\nu^2 - 1 = \frac{4 \varepsilon}{(1 - \varepsilon)^2} \quad \text{on the front}, \qquad \nu^2 - 1 = \frac{-4 \varepsilon}{(1 + \varepsilon)^2} \quad \text{on the back}$$

This form keeps its digits in `f32` when $\nu$ is close to 1. A $\nu$ that is already rounded has lost them, whichever way the shader then computes the difference.

With the stretched length $L$ and the masking $G_1$ of one direction, the density of the visible normals is $p_m$:

$$L(\omega) = \sqrt{\alpha^2 (\omega_x^2 + \omega_y^2) + \omega_z^2}, \quad G_1(\omega) = \frac{2 \lvert \omega_z \rvert}{\lvert \omega_z \rvert + L(\omega)}, \quad p_m(m) = \frac{D(m) \, G_1(\omega_o) \, c_o}{\mu_o}$$

The refraction lobe, with the cosine at the surface, and the density of a refracted sample are:

$$f_t \, \lvert \mu_i \rvert = t_j \, (1 - F) \, p_m(m) \, G_1(\omega_i) \, \frac{c_t}{(\nu c_t - c_o)^2}, \quad p_t = (1 - P) \, p_m(m) \, \frac{\nu^2 \, c_t}{(\nu c_t - c_o)^2}$$

$P$ is the probability $P_k$ of a reflection at this microfacet, for the wavelength of the density (TRN-10). The tint $t_j$ is $T_j$ when `transmission_depth` is 0, and otherwise 1.

The specification does not say whether the tint applies once for each object or at each interface. This design applies it at each interface, as the graph of MaterialX does [MATERIALX-OPENPBR], so light that crosses a solid object has the colour $T_j^2$.

$f_t$ is the form for radiance, which changes by the factor $1 / \nu^2$ when it crosses the interface. A sample therefore has the weight $t_j \, G_1(\omega_i) \, (1 - F) / (\nu^2 \, (1 - P))$. The weight in Equation 41 of Walter et al. [WALTER2007] does not have the factor $1 / \nu^2$, so a port of it makes the interior of glass too bright or too dark.

The lobes are reciprocal in the sense that holds for refraction:

$$\frac{f(\omega_o, \omega_i)}{n_o^2} = \frac{f(\omega_i, \omega_o)}{n_i^2}$$

The masking of a refraction is the product $G_1(\omega_o) \, G_1(\omega_i)$, as in Walter et al. [WALTER2007]. The reflection keeps the joint masking term of the lobe of COR-44. Section 5 returns the light that either form loses.

### 4.3. Shading Normal

TRN-7. A direction belongs to the reflection when it lies on the side of $\omega_o$ for both the shading and the geometric normal, and to the transmission when it lies on the other side for both. Any other direction has the value zero, as COR-55 already requires for reflections.

One function in the path tracer decides this for a BSDF sample and for a light sample. The BSDF knows only the shading normal, and its `evaluate` and `pdf` choose the lobe from the sign of $\mu_i$, which is the same decision for every direction that the function accepts. The two techniques of COR-46 then agree on every direction.

`sample` rejects a reflection with $\mu_i \le 0$ and a refraction with $\mu_i \ge 0$, and returns the density zero (COR-36). In a material with glass, it also rejects a sample of the opaque base or the metal with $\mu_i \le 0$. Without these checks, a reflection that ends below the surface would get the value and the density of a refraction, and the image would be biased.

At grazing angles, rounding in `pdf` can give the density 0 for a direction that `sample` drew. Such a sample is a rejected one in the sense of COR-36. The path ends without a division, and `accumulate` does not count the sample as invalid (COR-56), so a small amount of light is lost.

The origin of a transmitted ray, including a shadow ray, has the offset of COR-55 for the side on which the ray leaves.

### 4.4. Smooth Interface

TRN-8. The microfacet width of glass is never below the lower bound of COR-44, as for the other lobes, so glass with a `specular_roughness` of 0 still has a rough interface. Light sampling then finds a distant light of angle 0 in the reflection of the glass and behind it. A delta event would lose that light (TRN-17).

The price is a blur of about $10^{-3}$ radians at a roughness of 0, a shadow ray at almost every hit on glass, and rare bright pixels where a delta event would leave a dark shadow. The first is the same as on a metal.

The interface is smooth only when its index is so close to 1 that rounding would decide the microfacet of TRN-6. One limit $\varepsilon_{\min}$ gives this decision and the smallest index of a rough interface:

$$\varepsilon_{\min} = \frac{x}{2 + x}, \quad x = \frac{2^{-15}}{\alpha}$$

- When $\varepsilon_d < \varepsilon_{\min}$, the interface is smooth for every wavelength. This is the same as $\alpha \, (\eta'_d - 1) < 2^{-15}$.
- Otherwise the interface is rough for every wavelength, and each $\varepsilon_j$ is raised to at least $\varepsilon_{\min}$. The index $\eta'_j$ is then at least $1 + 2^{-15} / \alpha$.

The decision uses the material alone, so it is the same for every wavelength and from both sides. The second rule never changes $\varepsilon_d$.

Without the second rule, the dispersion could give a long wavelength an index of 1, or one too close to it, while $\varepsilon_d$ is above the limit. That wavelength would pass straight through a rough interface, where no density covers its direction, and its light would be lost.

A smooth interface has two delta events with $m = (0, 0, 1)$ and $c_o = \mu_o$. `evaluate` and `pdf` return 0 for them, and `sample` returns these values with `isDelta` set:

| Event | Direction | Value | Density |
| --- | --- | --- | --- |
| Reflection | $(-\omega_{o,x}, -\omega_{o,y}, \omega_{o,z})$ | $\kappa_j F_j$ on the front, $F_j$ on the back | $P_k$ |
| Refraction | That of TRN-5 for the hero wavelength | $t_j \, (1 - F_j) / \nu_j^2$ | $1 - P_k$ |

TRN-9 and TRN-10 multiply the value and the density by the share and the probability of the glass.

For an index close to 1, the length of $\omega_o + \nu \omega_i$ is close to 0, and rounding decides its direction. The error, relative to the length, is a few times $2^{-24} / \lvert \nu - 1 \rvert$, so above the limit it stays below about $2^{-9}$ of the lobe width $\alpha$ for each rounding.

At the limit, roughness typically turns the refracted light by about $2^{-15}$ radians near normal incidence. Some microfacets turn it further, and at grazing angles the turn is much larger. A smooth interface leaves out this turn.

The limit does not bound the turn of a reflection, which is about $2 \alpha$ whatever the index is. At a roughness of 0, the reflections of glass are therefore slightly blurred above the limit and perfectly sharp below it.

At an index close to the limit, a reflection is weak except at grazing angles and beyond the critical angle. There, and most of all after several total internal reflections, two indices on either side of the limit give visibly different images. At a roughness of 0 the limit is an index of about 1.03, far below that of real glass or water. `TRQ-4` asks whether to remove this approximation.

At $\eta' = 1$ the light passes straight through, and nothing is reflected.

### 4.5. Mixture with the Other Lobes

TRN-9. The glass takes the share $W$ of the dielectric base. With the lobes of COR-44 and COR-74 and the compensation lobe $f_c$ of TRN-11, the material is, without the cosines:

$$f = B \, f_{\mathrm{metal}} + (1 - B) \left( (1 - W) \, f_{\mathrm{opaque}} + W \, (f_r + f_t + f_c) \right)$$

$f_{\mathrm{opaque}}$ is the specular lobe together with the diffuse lobe. At $W = 0$ the material is that of COR-44.

OpenPBR gives no rule for a surface that light hits from the inside when $W$ is between 0 and 1. The renderer uses the same mixture there. The glass has the ratio $1 / \eta'$, and the metal and the opaque base scatter light as they do on the front, because COR-17 shades both sides of a surface alike.

This choice keeps every share reciprocal and within its energy, and the image does not jump when $W$ approaches 0. Giving the glass the full weight on the back would not be reciprocal, because light would enter with the share $W$ and leave with the share 1.

TRN-10. `sample` first picks a lobe with a probability proportional to its weight, as in COR-75. These weights replace those of COR-75:

| Lobe | Weight |
| --- | --- |
| Specular | That of COR-75, with $(1 - B)(1 - W)$ in place of $1 - B$ |
| Diffuse | That of COR-75 times $1 - W$ |
| Compensation of the metal | That of COR-75 |
| Interface of the glass | $(1 - B) \, W \, E_o(\mu_o)$, with $E_o = 1$ for a smooth interface |
| Compensation of the glass | $(1 - B) \, W \, (1 - E_o(\mu_o))$ |

$E_o$ is the albedo of TRN-11 at the index $\eta'_d$, so the weights are the same for every wavelength. For the interface of the glass, `sample` draws a microfacet from $p_m$ and then reflects with the probability $P_k$ and refracts with $1 - P_k$:

$$P_k = \frac{a \, F_k}{a \, F_k + b \, (1 - F_k)}$$

On the front $a$ is $\mathrm{mean}_j(\kappa_j)$, and on the back it is 1. $b$ is $\mathrm{mean}_j(t_j)$. When the denominator is 0, the sample is rejected, and the value is 0 as well.

$F_k$ is the Fresnel term at the wavelength $\lambda_k$ for the microfacet of that wavelength. Every other quantity is the same whichever wavelength is the hero, so `pdf` can state the density for each wavelength, as COR-29 needs. A wavelength beyond the critical angle has $F_k = 1$, so a path never picks a refraction that does not exist.

The choice between reflection and refraction uses the fourth value of the BSDF set of COR-78, and so does the choice of the side in TRN-11.

## 5. Energy

TRN-11. A rough interface loses the light that meets a second microfacet. A compensation lobe returns it, as the lobe of COR-44 does for a metal.

$E_o(\mu)$ is the total albedo of the interface for a ray on the side of $\omega_o$. It counts the reflected and the refracted light without tints, and the refracted light with the factor $\nu^2$, which turns radiance back into power. $\omega_r$ and $\omega_t$ are the reflected and the refracted direction for the microfacet $m$, $G_2$ is the joint masking term of the reflection, and a bracket is 1 when its condition holds and otherwise 0:

$$E_o(\mu_o) = \int p_m(m) \left( F \, \frac{G_2(\omega_o, \omega_r)}{G_1(\omega_o)} \, [\omega_{r,z} > 0] + (1 - F) \, G_1(\omega_t) \, [\omega_{t,z} < 0] \right) d\omega_m$$

The lost light is $M = 1 - E$. $M_{\mathrm{out}}$ is that from outside, with $\nu = \eta'$, and $M_{\mathrm{in}}$ is that from inside, with $\nu = 1 / \eta'$. $I_{\mathrm{out}}$ and $I_{\mathrm{in}}$ are their integrals $I = 2 \int_0^1 M(\mu) \, \mu \, d\mu$. The subscripts $o$ and $i$ stand for the sides of $\omega_o$ and $\omega_i$.

Of the light that is lost on one side, the share $\sigma_o$ leaves on the other side, and the rest returns on the same side. Without the cosine, the lobe is:

$$f_c = (1 - \sigma_o) \, \frac{M_o(\mu_o) \, M_o(\mu_i)}{\pi \, I_o} \quad (\mu_i > 0), \qquad f_c = t_j \, \frac{\sigma_o}{\nu^2} \, \frac{M_o(\mu_o) \, M_i(\lvert \mu_i \rvert)}{\pi \, I_i} \quad (\mu_i < 0)$$

The integral of $M(\mu) \, \mu / (\pi I)$ over a hemisphere is 1. Without the tint, the lobe therefore returns $(1 - \sigma_o) \, M_o(\mu_o)$ on the same side. On the other side it returns $\sigma_o \, M_o(\mu_o)$, after the factor $\nu^2$ that turns radiance into power. The sum is the lost light, for any share.

The part on the same side is symmetric in the two directions. The part on the other side is reciprocal in the sense of TRN-6 when the two shares satisfy one condition:

$$\sigma_{\mathrm{out}} \, I_{\mathrm{out}} = \eta'^2 \, \sigma_{\mathrm{in}} \, I_{\mathrm{in}}$$

Energy and reciprocity therefore leave one parameter free. The design assumes that light from outside that meets several microfacets splits as light that meets one does. This is a model of the material, because the path of the light between the microfacets is unknown.

The mean over the hemisphere, weighted by the cosine, gives the split of light that meets one microfacet. $J$ is the integral in the denominator of COR-74 at the same roughness and $\varepsilon_j$. The mean reflected light is $1 - J$, and the mean of the reflected and the refracted light together is $1 - I_{\mathrm{out}}$. The refracted part is their difference $J - I_{\mathrm{out}}$, so the shares are:

$$\sigma_{\mathrm{out}} = \min\left(\max\left(0, \frac{J - I_{\mathrm{out}}}{1 - I_{\mathrm{out}}}\right), \frac{\eta'^2 \, I_{\mathrm{in}}}{I_{\mathrm{out}}}\right), \quad \sigma_{\mathrm{in}} = \frac{\sigma_{\mathrm{out}} \, I_{\mathrm{out}}}{\eta'^2 \, I_{\mathrm{in}}}$$

The upper limit keeps $\sigma_{\mathrm{in}}$ at 1 or below, and the lower one keeps $\sigma_{\mathrm{out}}$ at 0 or above. Both guard against the interpolation error of the tables.

Every quantity in the lobe uses the $\varepsilon_j$ of its wavelength, after the limit of TRN-8. Closed glass would otherwise gain or lose light in a lit room, because the lobe has to return what the interface loses at that wavelength.

`sample` picks the other side with the probability $h$, which is $\sigma_o$ at the index $\eta'_d$, limited to the range 0.01 to 0.99. It then draws the cosine from the density $p$ of the compensation lobe of COR-75. The density of the lobe is $(1 - h) \, p(\mu_i)$ on the same side and $h \, p(\lvert \mu_i \rvert)$ on the other side.

This density is the same for every hero wavelength, as COR-29 allows. The limits of $h$ keep it above zero for a wavelength whose share is above zero while that at $\eta'_d$ is 0, and the same holds for the other side.

These cases need a rule of their own:

- At $\varepsilon_j = 1$, the shader sets both shares to 0. The light is then only reflected, as TRN-4 requires for the interface. The formula for the back would otherwise divide infinity by infinity.
- At a smooth interface, $f_c$ is 0, because a delta event loses no light.
- For a large $\eta'$, the shader computes $\sigma_o / (\nu^2 I_i)$ as $\sigma_{\mathrm{out}} / (\eta'^2 I_{\mathrm{in}})$ on the front and as $\sigma_{\mathrm{out}} / I_{\mathrm{in}}$ on the back. No intermediate result then grows with $\eta'^2$ and cancels.

Two tables hold $M_{\mathrm{out}}$ and $M_{\mathrm{in}}$, with the grid, the axes, and the generator of COR-74. $\varepsilon$ is the axis for the index on both sides. Two small tables hold $I_{\mathrm{out}}$ and $I_{\mathrm{in}}$, computed from the interpolated $M$ as COR-74 does. Outside the index range of COR-74, the spacing of these tables is part of `COQ-8`.

For $M$, the generator averages over twice as many azimuths of the microfacet normal as for $E$, because the error from inside is otherwise too large.

The files have the format of COR-74, and there is one for each side. A file leaves out the entries at $\varepsilon = 1$, because a complete table exceeds the largest file that the git hooks accept. The interface only reflects there, so the loader fills these entries with $1 - E$ from the first table of COR-74. The entries at an index of 1 are not zero here, so the files keep them. A third file holds both integrals, with the side as its last axis.

The tables hold $M$ and not $E$, because an `f32` close to 1 cannot hold the small loss of an interface with a small $\alpha$. The first table of COR-74 holds $E$, and it stays as it is beside the new ones. Its rounding changes the diffuse lobe and the compensation of the metal by far less than the tolerance of COR-69, and it affects glass only through the split $J$, which does not change the energy.

The alternative is the gain of Turquin [TURQUIN], which divides $f_r + f_t$ by $E_o(\mu_o)$. This table compares the two:

| Property | Compensation lobe | Gain on $\omega_o$ |
| --- | --- | --- |
| Energy | Exact up to the tables | Exact up to the tables |
| Reciprocal | Yes | No |
| Direction of the returned light | Spread over both sides | That of the single scattering |
| Extra lobe and lookups at $\mu_i$ | Yes | No |
| Rough surface with an index close to 1 | A haze behind the surface | Correct only at an index of exactly 1, where the light passes straight |

The project uses reciprocal lobes for the metal and for the diffuse base, and its tests exchange the directions of every lobe. A one-way path tracer does not need reciprocity, but a later method that also traces paths from the lights does, such as one for caustics (`OPQ-7`).

This design therefore proposes the lobe. Its known fault is the haze behind rough glass with an index close to 1. There $\sigma_{\mathrm{out}}$ approaches 1, so the lobe transmits nearly all of the lost light and spreads it, while real light would pass almost straight through. The haze grows with the roughness.

The image also jumps where TRN-8 switches to a smooth interface, because the haze ends there. At a roughness of 0 the lost light is too small for the haze to show, and the jump there comes from the reflections (TRN-8). A later version can blend the lobe with a gain at such an index, at the cost of exact reciprocity there.

## 6. Dispersion

TRN-12. The index at the wavelength $\lambda$ follows the two terms of Cauchy with the constants of OpenPBR [OPENPBR112]. The effective Abbe number $V$ is `transmission_dispersion_abbe_number` divided by `transmission_dispersion_scale`, and a scale of 0 means no dispersion.

With the wavelengths $\lambda_F = 486.1$ nm, $\lambda_d = 587.6$ nm, and $\lambda_C = 656.3$ nm, an Abbe number is defined as $V = (\eta - 1) / (n(\lambda_F) - n(\lambda_C))$, where $\eta$ is the index at $\lambda_d$. Solving $n(\lambda) = A_0 + A_1 / \lambda^2$ for these conditions gives:

$$n(\lambda) = \max\left(1, \, \eta + \frac{\eta - 1}{V} \, \frac{\lambda^{-2} - \lambda_d^{-2}}{\lambda_F^{-2} - \lambda_C^{-2}}\right)$$

The limit of 1 has an effect only for $V$ below about 0.76, far below any real glass, and the extension of glTF for dispersion has the same limit [GLTF-DISPERSION]. A $1 / V$ that is not finite in `f32` is an `InvalidValue` error.

`specular_weight` then acts on $n(\lambda)$ as in TRN-4, and the limit of TRN-8 follows. With a `specular_weight` other than 1, the index $\eta'$ no longer has the Abbe number $V$, because the weight does not scale $\eta' - 1$ by the same factor at every wavelength.

The dispersion acts on the interface of the glass and on its compensation lobe. The opaque base and the metal use the index at $\lambda_d$.

TRN-13. The wavelengths are combined by COR-29 and COR-31, and glass adds no mechanism of its own. `shade` multiplies $r_k$ by the ratio $p_k / p_0$ of the densities at every event and calls `keepHero` after a sample with `isDispersive`. Three cases follow.

At a refraction through a rough interface, `sample` refracts with the index of the hero wavelength. `evaluate` and `pdf` then compute the microfacet of TRN-6 for each wavelength from the same two directions. All wavelengths survive, and `isDispersive` is not set. A wavelength that cannot refract into this direction has the value and the density 0.

At a smooth refraction, only the hero wavelength has a density for the direction. `isDispersive` is set when the $\varepsilon_j$ differ. It is not set when they are equal although the material has dispersion, as at an index of 1.

At a reflection, rough or smooth, the microfacet and the direction are the same for every wavelength, but the sampler would have picked the reflection with the probability $P_k$ if $\lambda_k$ were the hero. The densities therefore differ, and no wavelength is lost. For untinted glass with $W = 1$ and $B = 0$, where $P_k = F_k$, a smooth reflection changes the two values of the path to:

$$\beta_j \leftarrow \beta_j \, \frac{F_j}{F_0}, \quad r_k \leftarrow r_k \, \frac{F_k}{F_0}, \quad \text{so that} \quad \frac{\beta_j}{\mathrm{mean}(r)} = \frac{F_j}{\mathrm{mean}_k(F_k)}$$

The last equation holds when $\beta$ and $r$ were 1 before the event.

`isDispersive` is not set. Calling `keepHero` here would also be unbiased, but it would add colour noise to every reflection on glass. Leaving $r_k$ unchanged would be biased.

A probability from the mean of $F$ over the wavelengths would give the reflection the same contribution. It would also pick a refraction for a hero wavelength beyond the critical angle, where none exists.

TRN-22. When $\alpha$ is small, the densities of two wavelengths for one direction can differ by many orders of magnitude, so $\beta$ and $r$ can become very large along a path through several such interfaces. After each BSDF sample on a material with glass, and after `keepHero`, `shade` therefore divides $\beta$, $r$, and the ratio $s$ of COR-46 by the largest $r_k$. The path ends when that value is 0.

No $r_k$ then exceeds 1, and $\beta$ stays within the range of `f32` on long paths. Other materials need no division, because their densities are the same for every wavelength and leave $r$ unchanged.

Every contribution of COR-29 and COR-46 and the survival probability of TRN-18 divide $\beta$ by a sum of terms in $r$ and $s$, so a common factor cancels and the estimate does not change. $s$ has to be divided too, or the MIS weight of the next light would be wrong. $r_0$ is then no longer always 1, and no formula needs it to be.

TRN-14. The RGB build renders glass without dispersion (`DEC-31`), with the index at $\lambda_d$. `Render::new` then returns the warning `IgnoredDispersion` with the number of glass materials on visible instances whose `transmission_dispersion_scale` is above 0. The number includes a material whose dispersion the spectral build would not show either, such as one with an index of 1. It is a warning and not an error, because a scene that renders in one colour build also renders in the other (COR-43).

This design leaves out the method of Adobe's BSDF, which draws a random wavelength for each RGB component [OPENPBR-BSDF], because the spectral build is the default and gives the correct colours.

## 7. Interior

### 7.1. Current Medium

TRN-15. Each path stores one current medium, as the index of its material in `materials` plus 1, or 0 for none. Only a transmission changes it:

| Event | Current medium afterwards |
| --- | --- |
| Transmission from the front to the back | The material of the surface |
| Transmission from the back to the front | None |
| Reflection, on either side | Unchanged |

The geometric normal decides the side, and TRN-7 makes the shading normal agree with it. A path starts with no medium.

The renderer cannot tell whether a mesh is closed, so it gives no error for these situations. This table states the result of each:

| Situation | Result |
| --- | --- |
| Closed meshes that do not touch | Correct |
| Opaque object inside glass, or partly inside it | Correct. A hit on the object does not change the medium, so the light is absorbed on the way to it and back |
| Hollow glass, whose inner surface has its front towards the hollow | Correct |
| Closed glass inside other glass, or two overlapping pieces | Each surface refracts as if it were in air. After the path leaves one of the pieces, the glass that it is still in does not absorb |
| Open mesh, such as a single plane | A path that crosses it keeps the medium until it leaves another surface through its back. Coloured glass then absorbs all light that comes from infinity |
| Camera inside glass | The refraction is correct. The glass does not absorb until the path enters glass again |
| A wall thinner than the offset of COR-55 | The path can miss the second surface and keep the medium |

A camera inside glass measures the radiance in the glass, which is $\eta'^2$ times that outside.

Priorities remove the errors for nested and overlapping glass [SCHMIDT2002]. Each material then has a priority, and a path stores a short list of the media that it is in.

An entry of that list identifies a material, as the single value does here, so the list can replace the value without a change to TRN-16. The entries also give the index of the surroundings for TRN-5.

### 7.2. Absorption

TRN-16. Light that travels the distance $\ell$ in the current medium is multiplied by the transmittance:

$$\tau_j(\ell) = \exp\left(\frac{\ell}{d} \, \ln T_j\right) = T_j^{\ell / d}$$

The transmittance is 1 when `transmission_depth` is 0, when $T_j$ is 1, or when $\ell$ is 0. Otherwise, it is 0 when $T_j$ is 0. The shader handles these cases first, because the formula can otherwise multiply 0 by infinity.

The renderer applies the transmittance to every segment in a medium:

- `intersect` multiplies the emission of the surface that the ray hits, and then the throughput $\beta$, by $\tau(\ell)$ for the distance to the hit.
- `intersect` multiplies the emission of each light on the ray by $\tau$ for the distance to that light.
- `shade` multiplies the light of a shadow ray by $\tau$ for the distance to the light. The medium is that of the side to which the shadow ray leaves, by the table of TRN-15.

A distant light and a dome light have the distance of COR-36, the largest finite `f32`. A ray that leaves the scene inside coloured glass therefore collects nothing from them.

The transmittance changes $\beta$ and no density, so $r$ and the weights of COR-46 stay as they are. Both techniques use the same rule for the same segment, and so they estimate the same image.

The RGB build applies the formula to each component. The two builds agree at the length $d$ for neutral light, and can differ at other lengths, because a power of a spectrum is not a power of its RGB value.

## 8. Light through Glass

TRN-17. A shadow ray stops at glass as at every other surface, so the `shadow` shader does not change. Light sampling at a rough interface also covers the directions on the far side.

The side on which the light lies is known only after the sample. At glass, `shade` therefore samples the light twice with the same random numbers, from the offset origin on each side (TRN-7). A sample counts only when its direction leaves on the side of its origin.

When both samples count, `shade` picks one at random with equal probability and multiplies its light by 2, so each hit still has one shadow ray. The third value of the light set of COR-78 makes this choice. A dome light also uses that value, but its direction does not depend on the origin, so only one of its two samples can count.

This choice relies on `choose` returning the same light for both origins, as the uniform choice of COR-46 does. With a dome light for one origin and another light for the other, both samples could count, and the third value would decide the position in the texel and the side at once. A light sampler that depends on the position has to settle this first.

The direction, the distance, and the density $p_l$ of a light sample all belong to the origin of its shadow ray. A BSDF sample that leaves on that side starts at the same origin, so both techniques of COR-46 compute the same $p_l$, also for a light close to the surface.

Light that reaches a point through glass or by a reflection on it is then found in two ways. A BSDF sample can meet the light, and light sampling at the last interface before the light can find it. The second way needs a rough interface, because `evaluate` returns 0 for the delta events of TRN-8.

This table states what each kind of light gives at an interface of low roughness and at a smooth one:

| Light | Low roughness | Smooth |
| --- | --- | --- |
| Dome, large sphere, large rectangle, emitting surface | Moderate noise | Moderate noise |
| Small sphere or rectangle, distant light with a small angle, small bright part of a dome | The shadow of the glass is dark with rare bright pixels | The same |
| Distant light of angle 0 | Behind the glass, more noise than for a small light. A highlight that the camera sees on the glass has little noise | Never found |

Every entry except the last is noise. The weights of COR-46 count every path once, and one of the two ways has a chance above zero to find the light, so the image converges to the correct one.

The last entry is a bias. No BSDF sample can meet a light that covers no solid angle, and light sampling finds nothing at a delta event. The light of a distant light of angle 0 is therefore missing in three places:

- In the reflection of the smooth interface, where the highlight is absent.
- Behind the smooth interface, so its shadow is black.
- On every surface that this reflected or refracted light would reach.

The bias concerns only glass with an index close to 1, because TRN-8 makes no other interface smooth. A distant light with a small angle avoids it. A metal does not have the bias, because its smallest microfacet width lets light sampling find the highlight (COR-44).

The scene model has no point light, because the radius of a sphere light is above zero (SCN-53).

A shadow ray that passes through glass in a straight line would ignore the refraction and put the light in the wrong place, and BSDF samples would count the same light again. Methods for caustics are the subject of `OPQ-7`.

TRN-18. A refraction multiplies the throughput $\beta$ by $1 / \nu^2$, so $\beta$ falls when a path enters glass and rises again when it leaves. The rule of COR-47 would read this fall as a loss and end too many paths inside glass. The survival probability is therefore:

$$q = \min\left(0.95, \, n_m^2 \, \frac{\max_j \beta_j}{\mathrm{mean}(r)}\right)$$

$n_m$ is $\eta'_d$ of the current medium, or 1 without one. It cancels the factor of the interface that the path entered through and needs no state besides the current medium. In the situations of TRN-15 in which the medium is wrong, only the noise changes.

$n_m$ uses the fixed wavelength $\lambda_d$ and not the hero wavelength, because the probability has to be the same whichever wavelength of the path is the hero. Otherwise $r$ would have to include it (COR-47).

## 9. Thin-Walled Glass

TRN-19. Thin-walled glass, such as a window made of a single plane, comes after the first version (`DEC-32`). Until then it is the error of TRN-2.

It has no interior and does not bend the light, and it needs lobes of its own for the reflections between its two faces.

Its main use is a window that lets light in. That needs shadow rays that pass through several smooth panes and carry a transmittance for each wavelength, and it needs a rule that keeps BSDF samples from counting the same light again.

A user can model a window as a closed box.

## 10. Data, Memory, and Cost

TRN-20. One path tracing kernel renders scenes with and without glass. The renderer knows from the translated materials whether a visible instance has $W > 0$ and $B < 1$, and sets `hasGlass` in `PathSettings` to 1 or 0. The shaders read and write the buffer `medium` only when it is 1.

The alternative is a constant at link time that removes the code for glass from a second variant of the kernel. Each such constant would double the variants to compile and check. No clear difference in the time per pass was found for a scene without glass, but the start takes longer, because the code for glass is always compiled. `TRQ-9` asks whether one kernel is worth that.

Only a scene with glass needs the data of this table. In any other scene, each of these buffers has one element, as `sequenceSums` does (COR-40), and the shaders do not read them:

| Buffer | Element | Size |
| --- | --- | --- |
| `medium` in `PathData` | `u32` | 4 bytes for each slot |
| `lost` in `SpecularAlbedo`, with $M_{\mathrm{out}}$ and then $M_{\mathrm{in}}$ | `f32` | 1 MiB |
| `lostIntegral` in `SpecularAlbedo`, with $I_{\mathrm{out}}$ and then $I_{\mathrm{in}}$ | `f32` | 16 KiB |

`generate` sets `medium` to 0, `intersect` reads it, and `shade` reads it and writes it.

The record of a material grows by three elements, which is 48 bytes for each material in every scene. They hold `transmission_color` as RGB and as coefficients, $W$, the $d$ of TRN-3, and the $1 / V$ of TRN-12.

`IColor` has the type `Indices` (COR-26), because the BSDF computes a microfacet for each index of refraction. `refractiveIndices` returns the indices of TRN-12, and `raisedTo` computes the power of TRN-16.

In `SurfaceInputs` (COR-36), `transmissionTint` is the $t_j$ of TRN-6, `interiorIndices` holds the indices of TRN-12, `transmissionWeight` is $W$, and `isFront` is the side of the hit.

A rough interface whose $\varepsilon_j$ differ costs one microfacet for each wavelength in each call of `evaluate` and `pdf`. When they are equal, without dispersion or because TRN-8 raised all of them to $\varepsilon_{\min}$, one microfacet serves every wavelength. The compensation lobe likewise needs its lookups for each wavelength: $M_o$ at $\mu_o$, $I_{\mathrm{out}}$, $I_{\mathrm{in}}$, and $J$ once for each hit, and $M_i$ for each incoming direction.

Segments inside glass load part of the record of the medium in `intersect` and in `shade`. A path through a glass object also has at least two more interactions, which count towards `max_depth`.

## 11. Tests

TRN-21. These layers join those of Section 14 of `docs/design/rendering-core.md`. The first runs without a GPU, and the others run on a GPU in both colour builds where the feature exists in both:

| Layer | Oracle | What it catches |
| --- | --- | --- |
| Tables of the interface | A sample of the entries, computed again, and a separate integration of both lobes from each side | Wrong data, and a wrong generator |
| Lobes | The formulas in `f64` on the CPU, with a separate density for each wavelength | A wrong half vector, solid angle, or Fresnel term, on either side and beyond the critical angle |
| Reciprocity | The same directions exchanged, with the factors $n_o^2$ and $n_i^2$ of TRN-6 | A missing or doubled squared index, and a compensation lobe with a wrong split |
| Energy of one interface | The integral of the reflection plus $\nu^2$ times that of the transmission, which is 1 within the tolerance and for the cosines and indices of COR-69, from the front and from the back. The layer checks the hero wavelength, and at a higher roughness every wavelength of the path | Lost or added light that cancels between entering and leaving |
| `sample` against `pdf` | The chi-squared test around the reflected direction from both sides and around the refracted direction from the front. One more bin holds the samples in all other directions and the rejected ones | A density that does not match its sampler, and a rejected reflection that is taken for a refraction |
| Closed clear glass in a constant environment | The radiance of the environment, for smooth, rough, dispersive, and partly transmissive glass, including a smooth interface beside an opaque base, with a depth at which the light still missing is within the tolerance. One glass has a dispersion that takes some wavelengths to the smallest index | A wrong weight between lobes, wavelengths, or techniques, wrong Russian roulette, and a wavelength whose light is lost at the smallest index |
| Prism | Snell's law at both faces for each wavelength, with several numbers of wavelengths | A wrong index, ratio, or direction, and wavelengths that share a direction |
| Slab | $\tau$ for the length of the path, with the reflections at the two faces computed separately, and for several values of `metres_per_unit`. With a `transmission_depth` of 0, the tint at each face instead | A wrong absorption, unit, or tint |
| Absorption on every kind of segment | One technique at a time (COR-46), with a light and an opaque object inside coloured glass | A segment without absorption, and two techniques that disagree |
| Light close to glass | One technique at a time (COR-46), with a light behind the surface and one that reaches through it | A light sample whose density belongs to the wrong origin, and a wrong choice between the two sides (TRN-17) |
| Number of wavelengths | Agreement of 1, 4, and 8 wavelengths within the statistical error, on smooth and on rough dispersive glass | A wrong $r_k$ at a reflection or at a rough refraction |
| Limits | A small $W$ against $W = 0$, a small dispersion against none, and rough against smooth on both sides of the limit of TRN-8, at a roughness of 0. The scene shows the glass from the front, so the layer does not see the known jump at grazing angles (TRN-8) | A jump of the mean of the image at a limit |
| Dispersion in the RGB build | The same glass without dispersion, compared for equality, and the number in the warning | An RGB image that depends on the dispersion, and a missing warning (TRN-14) |

No layer compares the renderer with another one, so an error that this design and its tests share would stay hidden. `TRQ-8` asks for that comparison.

## 12. Open Questions

| Label | Question | Recommendation | Settled by |
| --- | --- | --- | --- |
| `TRQ-4` | Should glass with a roughness of 0 reflect and refract perfectly sharply at every index (TRN-8)? | Keep the smallest roughness until there is another way to find a distant light of angle 0, which a delta event loses (TRN-17) | A method that finds such a light in the reflection of smooth glass and behind it, and a comparison of the colour noise, because a smooth refraction with dispersion keeps only the hero wavelength (TRN-13) |
| `TRQ-8` | Does the renderer agree with pbrt-v4 [PBRT4] on glass with a roughness of 0? Rougher glass differs by design, because pbrt-v4 has another masking term and handles the lost light in another way | Compare before other work builds on the glass | Images of the same scene from both renderers, with the index of TRN-12 as a spectrum in pbrt-v4 |
| `TRQ-9` | Should the renderer specialize kernels by what a scene uses, such as glass (TRN-20)? | Keep one kernel until a measurement shows that the code for glass costs too much time in a scene without glass | The time per pass and the start-up time, with and without the code for glass, measured on an idle machine |

## 13. References

- [GLTF-DISPERSION] Khronos Group, the glTF extension `KHR_materials_dispersion`, <https://raw.githubusercontent.com/KhronosGroup/glTF/main/extensions/2.0/Khronos/KHR_materials_dispersion/README.md>.
- [MATERIALX-OPENPBR] MaterialX, the graph of OpenPBR in the file `libraries/bxdf/open_pbr_surface.mtlx`, <https://raw.githubusercontent.com/AcademySoftwareFoundation/MaterialX/main/libraries/bxdf/open_pbr_surface.mtlx>.
- [OPENPBR-BSDF] Adobe, `openpbr-bsdf`, <https://github.com/adobe/openpbr-bsdf>.
- [OPENPBR-DEV] Academy Software Foundation, "OpenPBR Surface", draft of version 1.2, <https://raw.githubusercontent.com/AcademySoftwareFoundation/OpenPBR/dev_1.2/index.html>.
- [OPENPBR112] Academy Software Foundation, "OpenPBR Surface", version 1.1.2, <https://raw.githubusercontent.com/AcademySoftwareFoundation/OpenPBR/v1.1.2/index.html>.
- [PBRT4] pbrt-v4, <https://github.com/mmp/pbrt-v4>.
- [SCHMIDT2002] Schmidt and Budge, "Simple Nested Dielectrics in Ray Traced Images", Journal of Graphics Tools 7(2), 2002.
- [TURQUIN] Turquin, "Practical multiple scattering compensation for microfacet models", undated, <https://blog.selfshadow.com/publications/turquin/ms_comp_final.pdf>.
- [WALTER2007] Walter et al., "Microfacet Models for Refraction through Rough Surfaces", Eurographics Symposium on Rendering, 2007, <https://www.graphics.cornell.edu/~bjw/microfacetbsdf.pdf>.
