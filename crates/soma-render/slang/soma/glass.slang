import soma.direction;
import soma.microfacet;
__exported import soma.bsdf;

static const float SMALLEST_BENDING = 1.0 / 32768.0;
static const float SMALLEST_SIDE_CHANCE = 0.01;

float smallestReflectionTerm(float width)
{
    float excess = SMALLEST_BENDING / width;
    return excess / (2.0 + excess);
}

struct Interface
{
    float term;

    float ratio()
    {
        return indexOfTerm(term);
    }

    float inverseRatio()
    {
        return (1.0 - term) / (1.0 + term);
    }

    float squaredRatioMinusOne()
    {
        return 4.0 * term / ((1.0 - term) * (1.0 - term));
    }

    float squaredCosineBehind(float cosine)
    {
        float inverse = inverseRatio();
        return 4.0 * term / ((1.0 + term) * (1.0 + term)) + inverse * inverse * cosine * cosine;
    }

    bool refracts(float cosine)
    {
        return abs(term) < 1.0 && squaredCosineBehind(cosine) > 0.0;
    }

    float fresnel(float cosine)
    {
        return refracts(cosine) ? dielectricFresnel(cosine, term) : 1.0;
    }

    float3 refracted(float3 outgoing, float3 normal)
    {
        float cosine = dot(outgoing, normal);
        float inverse = inverseRatio();
        float behind = sqrt(max(squaredCosineBehind(cosine), 0.0));
        return (cosine * inverse - behind) * normal - inverse * outgoing;
    }
}

struct Refraction
{
    float fresnel;
    float value;
    float density;

    static Refraction between(
        Microfacets microfacets, Interface side, float3 outgoing, float3 incoming)
    {
        Refraction none = { 1.0, 0.0, 0.0 };
        if (abs(side.term) >= 1.0)
            return none;
        float ratio = side.ratio();
        float3 normal = normalize(outgoing + ratio * incoming);
        normal = normal.z < 0.0 ? -normal : normal;
        float cosine = min(dot(outgoing, normal), 1.0);
        float behind = -dot(incoming, normal);
        if (!(cosine > 0.0 && behind > 0.0))
            return none;
        float difference = side.squaredRatioMinusOne() / (ratio * behind + cosine);
        float spread = microfacets.visibleDensity(outgoing, normal) * behind
            / (difference * difference);
        Refraction refraction;
        refraction.fresnel = side.fresnel(cosine);
        refraction.value = (1.0 - refraction.fresnel) * spread * microfacets.masking(incoming);
        refraction.density = ratio * ratio * spread;
        return refraction;
    }
}

struct Split
{
    float same;
    float other;
    float otherShare;

    static Split of(SpecularAlbedo albedo, float roughness, float term, bool isFront)
    {
        float own = albedo.lostIntegralAt(isFront, roughness, term);
        Split split = { 1.0 / own, 0.0, 0.0 };
        if (term >= 1.0)
            return split;
        float across = albedo.lostIntegralAt(!isFront, roughness, term);
        float outside = isFront ? own : across;
        float inside = isFront ? across : own;
        float transmitted = albedo.diffuseIntegralAt(roughness, term);
        Interface front = { term };
        float squaredIndex = front.ratio() * front.ratio();
        float limit = squaredIndex * inside / outside;
        float share = min(max((transmitted - outside) / (1.0 - outside), 0.0), limit);
        split.otherShare = isFront ? share : share / limit;
        split.same = (1.0 - split.otherShare) / own;
        split.other = isFront ? share / (squaredIndex * inside) : share / inside;
        return split;
    }
}

public struct GlassDirection
{
    public float3 incoming;
    public bool isAccepted;
}

public struct GlassScattering<C : IColor>
{
    public C value;
    public C interfaceDensity;
}

public struct Glass<C : IColor>
{
    SpecularAlbedo albedo;
    Microfacets microfacets;
    float3 outgoing;
    float roughness;
    bool isFront;
    public bool isSmooth;
    public bool isDispersive;
    C.Indices terms;
    C reflectedTint;
    C refractedTint;
    float reflectedMean;
    float refractedMean;
    C.Indices lostToSame;
    C.Indices lostToOther;
    float otherChance;
    public float lost;

    public static This fromSurface(
        SurfaceInputs<C> surface, SpecularAlbedo albedo, float3 outgoing, float indexTerm)
    {
        This glass;
        glass.albedo = albedo;
        glass.microfacets = Microfacets.ofRoughness(surface.roughness);
        glass.outgoing = outgoing;
        glass.roughness = surface.roughness;
        glass.isFront = surface.isFront;
        glass.reflectedTint = surface.isFront ? surface.specularColor : C.constant(1.0);
        glass.refractedTint = surface.transmissionTint;
        glass.reflectedMean = glass.reflectedTint.mean();
        glass.refractedMean = glass.refractedTint.mean();
        glass.setTerms(surface, indexTerm);
        glass.lostToSame = C.Indices.constant(0.0);
        glass.lostToOther = C.Indices.constant(0.0);
        glass.otherChance = 0.0;
        glass.lost = 0.0;
        if (!glass.isSmooth)
            glass.addLostLight(indexTerm);
        return glass;
    }

    [mutating]
    void setTerms(SurfaceInputs<C> surface, float indexTerm)
    {
        float smallest = smallestReflectionTerm(microfacets.width);
        isSmooth = indexTerm < smallest;
        isDispersive = false;
        terms = C.Indices.constant(0.0);
        for (int index = 0; index < C.Indices.COUNT; index++)
        {
            float term = reflectionTerm(surface.interiorIndices.at(index), surface.specularWeight);
            terms.set(index, isSmooth ? term : max(term, smallest));
            isDispersive = isDispersive || terms.at(index) != terms.at(0);
        }
    }

    [mutating]
    void addLostLight(float indexTerm)
    {
        float cosine = min(outgoing.z, 1.0);
        lost = albedo.lostAt(isFront, cosine, roughness, indexTerm);
        Split split = Split.of(albedo, roughness, indexTerm, isFront);
        otherChance = clamp(split.otherShare, SMALLEST_SIDE_CHANCE, 1.0 - SMALLEST_SIDE_CHANCE);
        for (int index = 0; index < distinctIndices(); index++)
        {
            float own = lost;
            if (isDispersive)
            {
                float term = terms.at(index);
                own = albedo.lostAt(isFront, cosine, roughness, term);
                split = Split.of(albedo, roughness, term, isFront);
            }
            lostToSame.set(index, own * split.same / PI);
            lostToOther.set(index, own * split.other / PI);
        }
    }

    int distinctIndices()
    {
        return isDispersive ? C.Indices.COUNT : 1;
    }

    C spread(C.Indices numbers)
    {
        return isDispersive ? C.ofIndices(numbers) : C.constant(numbers.at(0));
    }

    Interface side(int index)
    {
        return { isFront ? terms.at(index) : -terms.at(index) };
    }

    float2 chances(float fresnel)
    {
        float reflected = reflectedMean * fresnel;
        float refracted = refractedMean * (1.0 - fresnel);
        float total = reflected + refracted;
        return total > 0.0 ? float2(reflected, refracted) / total : float2(0.0);
    }

    public GlassScattering<C> scatter(float3 incoming)
    {
        GlassScattering<C> result = { C.constant(0.0), C.constant(0.0) };
        if (isSmooth || incoming.z == 0.0)
            return result;
        bool isReflected = incoming.z > 0.0;
        float height = min(abs(incoming.z), 1.0);
        float3 normal = normalize(outgoing + incoming);
        float cosine = clamp(dot(outgoing, normal), SMALLEST_COSINE, 1.0);
        float reflected = isReflected ? microfacets.reflected(outgoing, incoming, normal) : 0.0;
        float reflectedDensity = isReflected ? microfacets.reflectedDensity(outgoing, normal) : 0.0;
        C.Indices single = C.Indices.constant(0.0);
        C.Indices returned = C.Indices.constant(0.0);
        C.Indices density = C.Indices.constant(0.0);
        for (int index = 0; index < distinctIndices(); index++)
        {
            float missing =
                albedo.lostAt(isReflected == isFront, height, roughness, terms.at(index));
            float share = isReflected ? lostToSame.at(index) : lostToOther.at(index);
            returned.set(index, share * missing * height);
            if (isReflected)
            {
                float fresnel = side(index).fresnel(cosine);
                single.set(index, fresnel * reflected);
                density.set(index, chances(fresnel).x * reflectedDensity);
            }
            else
            {
                Refraction refraction =
                    Refraction.between(microfacets, side(index), outgoing, incoming);
                single.set(index, refraction.value);
                density.set(index, chances(refraction.fresnel).y * refraction.density);
            }
        }
        result.value = isReflected
            ? spread(single).times(reflectedTint).plus(spread(returned))
            : spread(single).plus(spread(returned)).times(refractedTint);
        result.interfaceDensity = spread(density);
        return result;
    }

    public float lostPdf(float3 incoming)
    {
        if (isSmooth)
            return 0.0;
        float chance = incoming.z > 0.0 ? 1.0 - otherChance : otherChance;
        return chance * microfacets.missingDensity(abs(incoming.z));
    }

    public GlassDirection sampleInterface(float4 random)
    {
        float3 normal = microfacets.sampleNormal(outgoing, random.xy);
        Interface hero = side(0);
        float2 chance = chances(hero.fresnel(min(dot(outgoing, normal), 1.0)));
        GlassDirection direction;
        if (random.w < chance.x)
        {
            direction.incoming = 2.0 * dot(outgoing, normal) * normal - outgoing;
            direction.isAccepted = direction.incoming.z > 0.0;
        }
        else
        {
            direction.incoming = hero.refracted(outgoing, normal);
            direction.isAccepted = chance.y > 0.0 && direction.incoming.z < 0.0;
        }
        return direction;
    }

    public GlassDirection sampleLost(float4 random)
    {
        GlassDirection direction;
        direction.incoming = microfacets.sampleMissing(random.xy);
        if (random.w < otherChance)
            direction.incoming.z = -direction.incoming.z;
        direction.isAccepted = true;
        return direction;
    }

    public BsdfSample<C> sampleSmooth(float random)
    {
        BsdfSample<C> result;
        float cosine = min(outgoing.z, 1.0);
        C.Indices fresnel = C.Indices.constant(0.0);
        C.Indices reflectedChance = C.Indices.constant(0.0);
        C.Indices refractedChance = C.Indices.constant(0.0);
        C.Indices squaredInverse = C.Indices.constant(0.0);
        for (int index = 0; index < distinctIndices(); index++)
        {
            float reflected = side(index).fresnel(cosine);
            float2 chance = chances(reflected);
            float inverse = side(index).inverseRatio();
            fresnel.set(index, reflected);
            reflectedChance.set(index, chance.x);
            refractedChance.set(index, chance.y);
            squaredInverse.set(index, inverse * inverse);
        }
        bool isReflected = random < reflectedChance.at(0);
        if (isReflected)
        {
            result.incoming = float3(-outgoing.xy, outgoing.z);
            result.value = reflectedTint.times(spread(fresnel));
            result.pdf = spread(reflectedChance);
        }
        else
        {
            C passed = C.constant(1.0).plus(spread(fresnel).scaled(-1.0));
            result.incoming = side(0).refracted(outgoing, float3(0.0, 0.0, 1.0));
            result.value = refractedTint.times(passed).times(spread(squaredInverse));
            result.pdf = spread(refractedChance);
        }
        result.isDelta = true;
        result.isDispersive = !isReflected && isDispersive;
        return result;
    }
}
