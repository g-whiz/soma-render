import soma.direction;
import soma.glass;
import soma.microfacet;
import soma.scene;
__exported import soma.bsdf;

static const float EDGE_COSINE = 1.0 / 7.0;
static const float MEAN_SCHLICK_SHARE = 1.0 / 21.0;
static const float MEAN_EDGE_TERM = 1.0 / 126.0;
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
    float glass;
    float lostInGlass;

    float opaque()
    {
        return specular + diffuse + scattered;
    }

    float total()
    {
        return opaque() + glass + lostInGlass;
    }
}

public struct OpenPbrBsdf<C : IColor> : ISurfaceBsdf<C>
{
    SurfaceInputs<C> surface;
    SpecularAlbedo albedo;
    Microfacets microfacets;
    float3 outgoing;
    float indexTerm;
    float opaqueShare;
    float glassShare;
    bool hasGlass;
    Glass<C> glass;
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
        bsdf.indexTerm = reflectionTerm(surface.ior, surface.specularWeight);
        float dielectricShare = 1.0 - surface.metalness;
        bsdf.opaqueShare = dielectricShare * (1.0 - surface.transmissionWeight);
        bsdf.glassShare = dielectricShare * surface.transmissionWeight;
        bsdf.hasGlass = outgoing.z > 0.0 && bsdf.glassShare > 0.0;
        bsdf.diffuse = C.constant(0.0);
        bsdf.scattered = C.constant(0.0);
        bsdf.weights = { 0.0, 0.0, 0.0, 0.0, 0.0 };
        if (outgoing.z > 0.0 && bsdf.opaqueShare > 0.0)
            bsdf.addDielectric();
        if (outgoing.z > 0.0 && surface.metalness > 0.0 && surface.specularWeight > 0.0)
            bsdf.addMetal();
        if (bsdf.hasGlass)
            bsdf.addGlass();
        return bsdf;
    }

    [mutating]
    void addDielectric()
    {
        float share = opaqueShare;
        float reflected = albedoAt(outgoing.z, indexTerm);
        float integral = albedo.diffuseIntegralAt(surface.roughness, indexTerm);
        diffuse = surface.baseColor.scaled(share * (1.0 - reflected) / integral);
        weights.specular += share * surface.specularColor.mean() * reflected;
        weights.diffuse += share * surface.baseColor.mean() * (1.0 - reflected);
    }

    [mutating]
    void addGlass()
    {
        glass = Glass<C>.fromSurface(surface, albedo, outgoing, indexTerm);
        weights.glass = glassShare * (1.0 - glass.lost);
        weights.lostInGlass = glassShare * glass.lost;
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
        if (!(outgoing.z > 0.0))
            return C.constant(0.0);
        return hasGlass
            ? mixedValue(glass.scatter(incoming).value, incoming)
            : evaluateOpaque(incoming);
    }

    C mixedValue(C ofGlass, float3 incoming)
    {
        return evaluateOpaque(incoming).plus(ofGlass.scaled(glassShare));
    }

    C evaluateOpaque(float3 incoming)
    {
        C value = C.constant(0.0);
        if (!(incoming.z > 0.0))
            return value;
        float3 normal = normalize(outgoing + incoming);
        float cosine = clamp(dot(outgoing, normal), SMALLEST_COSINE, 1.0);
        float specular = microfacets.reflected(outgoing, incoming, normal);
        if (opaqueShare > 0.0)
        {
            float fresnel = dielectricFresnel(cosine, indexTerm);
            float missing = 1.0 - albedoAt(incoming.z, indexTerm);
            value = surface.specularColor.scaled(opaqueShare * fresnel * specular)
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
        if (!(weights.total() > 0.0))
            return C.constant(0.0);
        return hasGlass
            ? mixedDensity(glass.scatter(incoming).interfaceDensity, incoming)
            : C.constant(opaqueDensity(incoming) / weights.total());
    }

    C mixedDensity(C ofInterface, float3 incoming)
    {
        float others = opaqueDensity(incoming) + weights.lostInGlass * glass.lostPdf(incoming);
        return ofInterface.scaled(weights.glass)
            .plus(C.constant(others))
            .scaled(1.0 / weights.total());
    }

    float opaqueDensity(float3 incoming)
    {
        if (!(incoming.z > 0.0))
            return 0.0;
        float3 normal = normalize(outgoing + incoming);
        float specular = microfacets.reflectedDensity(outgoing, normal);
        return weights.specular * specular
            + weights.diffuse * incoming.z / PI
            + weights.scattered * microfacets.missingDensity(incoming.z);
    }

    public BsdfSample<C> sample(float4 random)
    {
        float choice = random.z * weights.total();
        if (hasGlass && choice >= weights.opaque())
            return sampleGlass(random, choice < weights.opaque() + weights.glass);
        BsdfSample<C> result;
        if (choice < weights.specular)
            result.incoming = microfacets.sampleReflected(outgoing, random.xy);
        else if (choice < weights.specular + weights.diffuse)
            result.incoming = directionWithCosine(random.xy);
        else
            result.incoming = microfacets.sampleMissing(random.xy);
        if (hasGlass && !(result.incoming.z > 0.0))
            return rejected(result.incoming);
        return withDensity(result.incoming);
    }

    BsdfSample<C> sampleGlass(float4 random, bool isInterface)
    {
        if (glass.isSmooth)
        {
            BsdfSample<C> smooth = glass.sampleSmooth(random.w);
            smooth.value = smooth.value.scaled(glassShare);
            smooth.pdf = smooth.pdf.scaled(weights.glass / weights.total());
            return smooth;
        }
        GlassDirection direction =
            isInterface ? glass.sampleInterface(random) : glass.sampleLost(random);
        return direction.isAccepted
            ? withDensity(direction.incoming)
            : rejected(direction.incoming);
    }

    BsdfSample<C> withDensity(float3 incoming)
    {
        BsdfSample<C> result;
        result.incoming = incoming;
        if (hasGlass)
        {
            GlassScattering<C> scattered = glass.scatter(incoming);
            result.value = mixedValue(scattered.value, incoming);
            result.pdf = mixedDensity(scattered.interfaceDensity, incoming);
        }
        else
        {
            result.value = evaluate(incoming);
            result.pdf = pdf(incoming);
        }
        result.isDelta = false;
        result.isDispersive = false;
        return result;
    }

    BsdfSample<C> rejected(float3 incoming)
    {
        BsdfSample<C> result;
        result.incoming = incoming;
        result.value = C.constant(0.0);
        result.pdf = C.constant(0.0);
        result.isDelta = false;
        result.isDispersive = false;
        return result;
    }
}
