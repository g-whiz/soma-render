import soma.color;
import soma.scene;
import soma.texture;

public float3 baseColor<T : ITexture>(Material material, SurfacePoint point)
{
    TextureInputs inputs;
    inputs.color1 = material.baseColor;
    inputs.color2 = material.secondBaseColor;
    inputs.tiling = material.tiling;
    inputs.offset = material.offset;
    Rgb.Domain domain = {};
    Rgb color = material.hasTexture
        ? T.evaluate<Rgb>(inputs, point, domain)
        : Rgb.evaluate(material.baseColor, domain);
    return material.baseWeight * Rgb.toWorkingRgb(color, domain);
}

public float3 emission(Material material)
{
    Rgb.Domain domain = {};
    Rgb color = Rgb.evaluate(material.emissionColor, domain);
    return material.emissionLuminance * Rgb.toWorkingRgb(color, domain);
}
