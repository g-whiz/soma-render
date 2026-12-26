__exported import soma.color;
__exported import soma.scene;

public struct TextureInputs
{
    public SpectrumRecord color1;
    public SpectrumRecord color2;
    public float2 tiling;
    public float2 offset;
}

public interface ITexture
{
    static C evaluate<C : IColor>(TextureInputs inputs, SurfacePoint point, C.Domain domain);
}
