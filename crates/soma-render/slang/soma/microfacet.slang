import soma.constants;
import soma.direction;

static const float SPREAD_OF_MISSING_LIGHT = 2.0;
public static const float SMALLEST_COSINE = 1.0e-6;

public struct Microfacets
{
    public float width;

    public static Microfacets ofRoughness(float roughness)
    {
        Microfacets microfacets;
        microfacets.width = max(roughness * roughness, ALBEDO_SMALLEST_WIDTH);
        return microfacets;
    }

    float stretchedLength(float3 direction)
    {
        return length(float3(width * direction.xy, direction.z));
    }

    float density(float3 normal)
    {
        float squared = width * width;
        float spread = squared * normal.z * normal.z + dot(normal.xy, normal.xy);
        return squared / (PI * spread * spread);
    }

    public float reflected(float3 outgoing, float3 incoming, float3 normal)
    {
        float masking = outgoing.z * stretchedLength(incoming)
            + incoming.z * stretchedLength(outgoing);
        return 0.5 * density(normal) * incoming.z / masking;
    }

    public float reflectedDensity(float3 outgoing, float3 normal)
    {
        return 0.5 * density(normal) / (outgoing.z + stretchedLength(outgoing));
    }

    public float visibleDensity(float3 outgoing, float3 normal)
    {
        return 2.0 * density(normal) * dot(outgoing, normal)
            / (outgoing.z + stretchedLength(outgoing));
    }

    public float masking(float3 direction)
    {
        float height = abs(direction.z);
        return 2.0 * height / (height + stretchedLength(direction));
    }

    public float3 sampleNormal(float3 outgoing, float2 random)
    {
        float3 stretched = normalize(float3(width * outgoing.xy, outgoing.z));
        float3 middle = stretched + directionAroundPole(0.5 * (1.0 + stretched.z), random);
        return normalize(float3(width * middle.xy, middle.z));
    }

    public float3 sampleReflected(float3 outgoing, float2 random)
    {
        float3 normal = sampleNormal(outgoing, random);
        return 2.0 * dot(outgoing, normal) * normal - outgoing;
    }

    float missingSpread()
    {
        float spread = SPREAD_OF_MISSING_LIGHT * width;
        return spread * spread;
    }

    public float missingDensity(float cosine)
    {
        float spread = missingSpread();
        return cosine / (PI * (cosine * cosine + spread) * log(1.0 + 1.0 / spread));
    }

    public float3 sampleMissing(float2 random)
    {
        float spread = missingSpread();
        float height = spread * (exp(random.x * log(1.0 + 1.0 / spread)) - 1.0);
        height = saturate(height);
        return directionFromSquares(1.0 - height, height, random.y);
    }
}

public float reflectionTerm(float ior, float specularWeight)
{
    return min(sqrt(specularWeight) * (ior - 1.0) / (ior + 1.0), 1.0);
}

public float indexOfTerm(float indexTerm)
{
    return (1.0 + indexTerm) / (1.0 - indexTerm);
}

public float dielectricFresnel(float cosine, float indexTerm)
{
    float inverseIndex = (1.0 - indexTerm) / (1.0 + indexTerm);
    float inverseSquared = inverseIndex * inverseIndex;
    float contrast = 4.0 * indexTerm / ((1.0 + indexTerm) * (1.0 + indexTerm));
    float cosineSquared = cosine * cosine;
    float inside = sqrt(contrast + inverseSquared * cosineSquared);
    float across = inverseIndex * cosine + inside;
    float along = cosine + inverseIndex * inside;
    float perpendicular = contrast / (across * across);
    float parallel =
        contrast * (cosineSquared * (1.0 + inverseSquared) - inverseSquared) / (along * along);
    return 0.5 * (perpendicular * perpendicular + parallel * parallel);
}
