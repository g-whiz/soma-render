import soma.texture;

struct Edge : ISpectrum
{
    float position;

    float at(float wavelength)
    {
        return 0.25 + 0.5 * saturate(0.01 * (wavelength - position));
    }
}

public struct Filter : ITexture
{
    public static C evaluate<C : IColor>(TextureInputs inputs, SurfacePoint point, C.Domain domain)
    {
        Edge edge = {500.0};
        return C.evaluateReflectance(edge, domain).scaled(point.uv.x);
    }
}
