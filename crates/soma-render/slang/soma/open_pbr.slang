import soma.direction;
import soma.microfacet;
__exported import soma.bsdf;

static const float EDGE_COSINE = 1.0 / 7.0;
static const float MEAN_SCHLICK_SHARE = 1.0 / 21.0;
static const float MEAN_EDGE_TERM = 1.0 / 126.0;
static const float SMALLEST_COSINE = 1.0e-6;
static const float METAL_INDEX_TERM = 1.0;
static const float SMALLEST_METAL_WEIGHT = 0.01;

float power5(float value)
{
    float squared = value * value;
    return squared * squared * value;
}

float edgeTerm(float cosine)
{
    return cosine * (1.0 - cosine) * power5(1.0 - cosine);
}

C schlickBlend<C : IColor>(C facing, float share)
{
    return facing.scaled(1.0 - share).plus(C.constant(share));
}

struct LobeWeights
{
    float specular;
    float diffuse;
    float scattered;

    float total()
    {
        return specular + diffuse + scattered;
    }
}

public struct OpenPbrBsdf<C : IColor> : ISurfaceBsdf<C>
{
    SurfaceInputs<C> surface;
    SpecularAlbedo albedo;
    Microfacets microfacets;
    float3 outgoing;
    float indexTerm;
    C diffuse;
    C scattered;
    LobeWeights weights;

    public static This fromSurface(
        SurfaceInputs<C> surface, SpecularAlbedo albedo, float3 outgoing)
    {
        This bsdf;
        bsdf.surface = surface;
        bsdf.albedo = albedo;
        bsdf.microfacets = Microfacets.ofRoughness(surface.roughness);
        bsdf.outgoing = outgoing;
        bsdf.indexTerm =
            min(sqrt(surface.specularWeight) * (surface.ior - 1.0) / (surface.ior + 1.0), 1.0);
        bsdf.diffuse = C.constant(0.0);
        bsdf.scattered = C.constant(0.0);
        bsdf.weights = { 0.0, 0.0, 0.0 };
        if (outgoing.z > 0.0 && surface.metalness < 1.0)
            bsdf.addDielectric();
        if (outgoing.z > 0.0 && surface.metalness > 0.0 && surface.specularWeight > 0.0)
            bsdf.addMetal();
        return bsdf;
    }

    [mutating]
    void addDielectric()
    {
        float share = 1.0 - surface.metalness;
        float reflected = albedoAt(outgoing.z, indexTerm);
        float integral = albedo.diffuseIntegralAt(surface.roughness, indexTerm);
        diffuse = surface.baseColor.scaled(share * (1.0 - reflected) / integral);
        weights.specular += share * surface.specularColor.mean() * reflected;
        weights.diffuse += share * surface.baseColor.mean() * (1.0 - reflected);
    }

    [mutating]
    void addMetal()
    {
        float share = surface.metalness;
        float reflected = albedoAt(outgoing.z, METAL_INDEX_TERM);
        float integral = albedo.diffuseIntegralAt(surface.roughness, METAL_INDEX_TERM);
        C fresnel = metalReflectance(MEAN_SCHLICK_SHARE, MEAN_EDGE_TERM);
        C kept = C.constant(1.0).plus(fresnel.scaled(-integral));
        C returned = fresnel.times(fresnel).scaled(1.0 - integral).dividedBy(kept);
        scattered = returned.scaled(share * (1.0 - reflected) / integral);
        float facing = max(metalFresnel(min(outgoing.z, 1.0)).mean(), SMALLEST_METAL_WEIGHT);
        weights.specular += share * facing * reflected;
        weights.scattered = share * returned.mean() * (1.0 - reflected);
    }

    float albedoAt(float cosine, float term)
    {
        return albedo.directionalAt(min(cosine, 1.0), surface.roughness, term);
    }

    C metalReflectance(float schlickShare, float edgeShare)
    {
        C missing = C.constant(1.0).plus(surface.specularColor.scaled(-1.0));
        C edge = schlickBlend(surface.baseColor, power5(1.0 - EDGE_COSINE)).times(missing);
        return schlickBlend(surface.baseColor, schlickShare)
            .plus(edge.scaled(-edgeShare / edgeTerm(EDGE_COSINE)))
            .scaled(surface.specularWeight)
            .saturated();
    }

    C metalFresnel(float cosine)
    {
        return metalReflectance(power5(1.0 - cosine), edgeTerm(cosine));
    }

    public C evaluate(float3 incoming)
    {
        C value = C.constant(0.0);
        if (!(outgoing.z > 0.0 && incoming.z > 0.0))
            return value;
        float3 normal = normalize(outgoing + incoming);
        float cosine = clamp(dot(outgoing, normal), SMALLEST_COSINE, 1.0);
        float specular = microfacets.reflected(outgoing, incoming, normal);
        if (surface.metalness < 1.0)
        {
            float fresnel = dielectricFresnel(cosine, indexTerm);
            float missing = 1.0 - albedoAt(incoming.z, indexTerm);
            value = surface.specularColor.scaled((1.0 - surface.metalness) * fresnel * specular)
                .plus(diffuse.scaled(missing * incoming.z / PI));
        }
        if (surface.metalness > 0.0)
        {
            float missing = 1.0 - albedoAt(incoming.z, METAL_INDEX_TERM);
            value = value.plus(metalFresnel(cosine).scaled(surface.metalness * specular))
                .plus(scattered.scaled(missing * incoming.z / PI));
        }
        return value;
    }

    public C pdf(float3 incoming)
    {
        if (!(incoming.z > 0.0 && weights.total() > 0.0))
            return C.constant(0.0);
        float3 normal = normalize(outgoing + incoming);
        float specular = microfacets.reflectedDensity(outgoing, normal);
        float density = weights.specular * specular
            + weights.diffuse * incoming.z / PI
            + weights.scattered * microfacets.missingDensity(incoming.z);
        return C.constant(density / weights.total());
    }

    public BsdfSample<C> sample(float4 random)
    {
        BsdfSample<C> result;
        float choice = random.z * weights.total();
        if (choice < weights.specular)
            result.incoming = microfacets.sampleReflected(outgoing, random.xy);
        else if (choice < weights.specular + weights.diffuse)
            result.incoming = directionWithCosine(random.xy);
        else
            result.incoming = microfacets.sampleMissing(random.xy);
        result.value = evaluate(result.incoming);
        result.pdf = pdf(result.incoming);
        result.isDelta = false;
        result.isDispersive = false;
        return result;
    }
}
