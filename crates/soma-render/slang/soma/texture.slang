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

public struct Checker : ITexture
{
    public static C evaluate<C : IColor>(TextureInputs inputs, SurfacePoint point, C.Domain domain)
    {
        float2 square = floor(point.uv * inputs.tiling - inputs.offset);
        float parity = square.x + square.y;
        bool isOdd = parity != 2.0 * floor(0.5 * parity);
        return C.evaluate(isOdd ? inputs.color1 : inputs.color2, domain);
    }
}
