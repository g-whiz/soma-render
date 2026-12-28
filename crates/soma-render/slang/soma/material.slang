import soma.bsdf;
import soma.color;
import soma.scene;
import soma.texture;

public C baseColor<T : ITexture, C : IColor>(
    Material material, SurfacePoint point, C.Domain domain)
{
    TextureInputs inputs;
    inputs.color1 = material.baseColor;
    inputs.color2 = material.secondBaseColor;
    inputs.tiling = material.tiling;
    inputs.offset = material.offset;
    C color = material.hasTexture
        ? T.evaluate<C>(inputs, point, domain)
        : C.evaluate(material.baseColor, domain);
    return color.scaled(material.baseWeight);
}

public SurfaceInputs<C> surfaceInputs<T : ITexture, C : IColor>(
    Material material, SurfacePoint point, C.Domain domain)
{
    SurfaceInputs<C> inputs;
    inputs.baseColor = baseColor<T, C>(material, point, domain);
    inputs.specularColor = C.evaluate(material.specularColor, domain);
    inputs.metalness = material.metalness;
    inputs.specularWeight = material.specularWeight;
    inputs.roughness = material.roughness;
    inputs.ior = material.ior;
    inputs.transmissionWeight = material.transmissionWeight;
    inputs.isFront = point.isFront;
    inputs.transmissionTint = C.constant(1.0);
    inputs.interiorIndices = C.Indices.constant(material.ior);
    if (material.isGlass())
    {
        inputs.interiorIndices = C.refractiveIndices(material.ior, material.dispersion, domain);
        if (material.absorptionLength == 0.0)
            inputs.transmissionTint = C.evaluate(material.transmissionColor, domain);
    }
    return inputs;
}

public C emission<C : IColor>(Material material, C.Domain domain)
{
    return C.evaluate(material.emissionColor, domain).scaled(material.emissionLuminance);
}

public float3 baseColorAsRgb<T : ITexture>(Material material, SurfacePoint point)
{
    Rgb.Domain domain = {};
    return Rgb.toWorkingRgb(baseColor<T, Rgb>(material, point, domain), domain);
}

public float3 emissionAsRgb(Material material)
{
    Rgb.Domain domain = {};
    return Rgb.toWorkingRgb(emission<Rgb>(material, domain), domain);
}
