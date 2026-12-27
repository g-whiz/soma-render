import soma.direction;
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
    C evaluate(float3 outgoing, float3 incoming);
    C pdf(float3 outgoing, float3 incoming);
    BsdfSample<C> sample(float3 outgoing, float4 random);
}

public interface ISurfaceBsdf<C : IColor> : IBsdf<C>
{
    static This fromBaseColor(C baseColor);
}

public struct Diffuse<C : IColor> : ISurfaceBsdf<C>
{
    public C albedo;

    public static This fromBaseColor(C baseColor)
    {
        return { baseColor };
    }

    public C evaluate(float3 outgoing, float3 incoming)
    {
        return albedo.times(pdf(outgoing, incoming));
    }

    public C pdf(float3 outgoing, float3 incoming)
    {
        return C.constant(max(incoming.z, 0.0) / PI);
    }

    public BsdfSample<C> sample(float3 outgoing, float4 random)
    {
        BsdfSample<C> result;
        result.incoming = directionWithCosine(random.xy);
        result.value = evaluate(outgoing, result.incoming);
        result.pdf = pdf(outgoing, result.incoming);
        result.isDelta = false;
        result.isDispersive = false;
        return result;
    }
}
