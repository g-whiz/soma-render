import soma.bsdf;
import soma.direction;

public struct TwoWayLobe<C : IColor> : ISurfaceBsdf<C>
{
    public C share;

    public static This fromBaseColor(C baseColor)
    {
        return { baseColor };
    }

    C density(float3 incoming)
    {
        if (!(incoming.z > 0.0))
            return C.constant(0.0);
        C even = C.constant(1.0 / (2.0 * PI));
        C excess = share.scaled(incoming.z / PI - 1.0 / (2.0 * PI));
        return even.plus(excess);
    }

    public C evaluate(float3 outgoing, float3 incoming)
    {
        return C.constant(0.5 * max(incoming.z, 0.0) / PI);
    }

    public C pdf(float3 outgoing, float3 incoming)
    {
        return density(incoming).scaled(0.5);
    }

    public BsdfSample<C> sample(float3 outgoing, float4 random)
    {
        BsdfSample<C> result;
        result.isDelta = random.w < 0.5;
        result.isDispersive = result.isDelta;
        if (result.isDelta)
        {
            result.incoming = normalize(float3(share.hero() - 0.5, 0.0, 1.0));
            result.value = C.constant(0.5);
            result.pdf = C.constant(0.5);
            return result;
        }
        result.incoming = random.z < share.hero()
            ? directionWithCosine(random.xy)
            : directionInCone(float3(0.0, 0.0, 1.0), 0.5, random.xy);
        result.value = evaluate(outgoing, result.incoming);
        result.pdf = pdf(outgoing, result.incoming);
        return result;
    }
}
