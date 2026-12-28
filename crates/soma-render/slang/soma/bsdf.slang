__exported import soma.albedo;
__exported import soma.color;

public struct BsdfSample<C : IColor>
{
    public float3 incoming;
    public C value;
    public C pdf;
    public bool isDelta;
    public bool isDispersive;
}

public interface IBsdf<C : IColor>
{
    C evaluate(float3 incoming);
    C pdf(float3 incoming);
    BsdfSample<C> sample(float4 random);
}

public struct SurfaceInputs<C : IColor>
{
    public C baseColor;
    public C specularColor;
    public C transmissionTint;
    public C.Indices interiorIndices;
    public float metalness;
    public float specularWeight;
    public float roughness;
    public float ior;
    public float transmissionWeight;
    public bool isFront;
}

public interface ISurfaceBsdf<C : IColor> : IBsdf<C>
{
    static This fromSurface(
        SurfaceInputs<C> surface, SpecularAlbedo albedo, float3 outgoing);
}
