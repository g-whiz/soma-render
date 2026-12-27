import soma.color;
import soma.texture;

public extern struct SceneColor : IColor;
public extern struct SceneTexture : ITexture = Checker;

public struct TextureCheckInputs
{
    public StructuredBuffer<float4> points;
    public SpectrumRecord color1;
    public SpectrumRecord color2;
    public SpectrumRecord light;
    public float2 tiling;
    public float2 offset;
}

public struct TextureCheckOutputs
{
    public RWStructuredBuffer<float4> colors;
}

public void textureCheckStage(TextureCheckInputs inputs, TextureCheckOutputs outputs, uint index)
{
    TextureInputs texture;
    texture.color1 = inputs.color1;
    texture.color2 = inputs.color2;
    texture.tiling = inputs.tiling;
    texture.offset = inputs.offset;
    SurfacePoint point = {};
    point.uv = inputs.points[index].xy;
    SceneColor.Domain domain = SceneColor.sampleDomain(inputs.points[index].z);
    SceneColor reflected = SceneTexture.evaluate<SceneColor>(texture, point, domain);
    SceneColor light = SceneColor.evaluate(inputs.light, domain);
    outputs.colors[index] = float4(SceneColor.toWorkingRgb(reflected.times(light), domain), 1.0);
}
