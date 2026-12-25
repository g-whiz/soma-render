import soma.texture;

public struct SolidTexture : ITexture
{
    public static C evaluate<C : IColor>(TextureInputs inputs, SurfacePoint point, C.Domain domain)
    {
        return C.evaluate(inputs.color1, domain);
    }
}

public extern struct SceneTexture : ITexture = SolidTexture;

public struct ProbeInputs
{
    public StructuredBuffer<float> uvs;
    public float4 color1;
    public float4 color2;
    public uint count;
}

public struct ProbeOutputs
{
    public RWStructuredBuffer<float4> colors;
    public RWStructuredBuffer<uint> counters;
}

public void probeStage(ProbeInputs inputs, ProbeOutputs outputs, uint index)
{
    if (index >= inputs.count)
        return;
    TextureInputs texture;
    texture.color1.coefficients = float4(0.0);
    texture.color1.rgb = inputs.color1;
    texture.color2.coefficients = float4(0.0);
    texture.color2.rgb = inputs.color2;
    texture.tiling = float2(1.0);
    texture.offset = float2(0.0);
    SurfacePoint point;
    point.uv = float2(inputs.uvs[2 * index], inputs.uvs[2 * index + 1]);
    Rgb.Domain domain = {};
    Rgb color = SceneTexture.evaluate<Rgb>(texture, point, domain);
    outputs.colors[index] = float4(Rgb.toWorkingRgb(color, domain), 1.0);
    InterlockedAdd(outputs.counters[0], 1);
}
