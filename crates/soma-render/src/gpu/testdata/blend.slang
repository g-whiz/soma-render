import soma.texture;

public struct Blend : ITexture
{
    public static C evaluate<C : IColor>(TextureInputs inputs, SurfacePoint point, C.Domain domain)
    {
        C first = C.evaluate(inputs.color1, domain);
        C second = C.evaluate(inputs.color2, domain);
        return first.scaled(1.0 - point.uv.x).plus(second.times(C.constant(point.uv.x)));
    }
}
