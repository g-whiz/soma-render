import soma.texture;

public struct Stripes : ITexture
{
    public static C evaluate<C : IColor>(TextureInputs inputs, SurfacePoint point, C.Domain domain)
    {
        float position = point.uv.x * inputs.tiling.x + inputs.offset.x;
        bool first = frac(position) < 0.5;
        if (first)
            return C.evaluate(inputs.color1, domain);
        return C.evaluate(inputs.color2, domain);
    }
}
