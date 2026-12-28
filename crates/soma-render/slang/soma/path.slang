import soma.constants;
import soma.direction;
import soma.material;
import soma.medium;
import soma.offset;
import soma.open_pbr;
import soma.random;
import soma.texture;
__exported import soma.bsdf;
__exported import soma.camera;
__exported import soma.film;
__exported import soma.light;
__exported import soma.scene;
__exported import soma.tracer;

public extern struct SceneColor : IColor;
public extern struct SceneTexture : ITexture = Checker;
public typealias ISceneBsdf = ISurfaceBsdf<SceneColor>;
public typealias DefaultBsdf = OpenPbrBsdf<SceneColor>;
public extern struct SceneBsdf : ISceneBsdf = DefaultBsdf;

static const uint NO_INSTANCE = 0xFFFFFFFF;
static const uint FIRST_ROULETTE_DEPTH = 3;
static const float LARGEST_SURVIVAL = 0.95;
static const uint SHADOW_COUNTER = 2;
static const uint HALF_OF_NUMBERS = 0x80000000;

public struct PathSettings
{
    public SampleId sample;
    public uint depth;
    public uint queue;
    public uint techniques;
    public uint groupsAcross;
    public uint hasGlass;

    public uint threadIndex(uint2 group, uint thread)
    {
        return 64 * (group.y * groupsAcross + group.x) + thread;
    }

    uint nextQueue()
    {
        return 1 - queue;
    }

    bool uses(uint technique)
    {
        return (techniques & technique) != 0;
    }

    uint4 bits(uint pixel, RandomSet set)
    {
        return randomBits(pixel, sample, set, depth);
    }
}

public struct PathData
{
    public RWStructuredBuffer<float4> origin;
    public RWStructuredBuffer<float4> direction;
    public RWStructuredBuffer<uint4> hit;
    public RWStructuredBuffer<float4> throughput;
    public RWStructuredBuffer<float4> ratio;
    public RWStructuredBuffer<float4> lightRatio;
    public RWStructuredBuffer<float4> radiance;
    public RWStructuredBuffer<float4> shadowOrigin;
    public RWStructuredBuffer<float4> shadowDirection;
    public RWStructuredBuffer<float4> shadowLight;
    public RWStructuredBuffer<uint> pathQueue;
    public RWStructuredBuffer<uint> nextPathQueue;
    public RWStructuredBuffer<uint> shadowQueue;
    public RWStructuredBuffer<uint> counters;
    public RWStructuredBuffer<uint> medium;

    uint loadMedium(PathSettings settings, uint slot)
    {
        return settings.hasGlass != 0 ? medium[slot] : NO_MEDIUM;
    }

    void storeMedium(PathSettings settings, uint slot, uint value)
    {
        if (settings.hasGlass != 0)
            medium[slot] = value;
    }

    uint push(uint counter)
    {
        uint position;
        InterlockedAdd(counters[counter], 1, position);
        return position;
    }

    void storeHit(uint slot, Hit hit)
    {
        this.hit[slot] = hit.isFound
            ? uint4(hit.instance, hit.triangle, asuint(hit.barycentrics))
            : uint4(NO_INSTANCE, 0, 0, 0);
    }

    Hit loadHit(uint slot)
    {
        uint4 stored = this.hit[slot];
        Hit hit = {};
        hit.isFound = stored.x != NO_INSTANCE;
        hit.instance = stored.x;
        hit.triangle = stored.y;
        hit.barycentrics = asfloat(stored.zw);
        return hit;
    }

    void addRadiance(uint slot, SceneColor light)
    {
        SceneColor.load(radiance, slot).plus(light).store(radiance, slot);
    }
}

public struct PathInputs
{
    public ConstantBuffer<SceneData> scene;
    public ConstantBuffer<Frame> frame;
    public ConstantBuffer<LightTable> lights;
    public ConstantBuffer<SpecularAlbedo> albedo;
    public ConstantBuffer<PathSettings> settings;
}

public struct PathOutputs
{
    public ConstantBuffer<PathData> path;
    public ConstantBuffer<Film> film;
}

uint2 pixelOfSlot(Frame frame, uint slot)
{
    return uint2(slot % frame.regionSize.x, slot / frame.regionSize.x);
}

Ray firstRay<K : ICamera>(K camera, Frame frame, uint slot, float2 place)
{
    uint2 pixel = pixelOfSlot(frame, slot);
    return camera.generate(float2(frame.imagePixel(pixel)) + place);
}

public void resetStage(PathSettings settings, PathData path)
{
    path.counters[settings.nextQueue()] = 0;
    path.counters[SHADOW_COUNTER] = 0;
}

public void generateStage(Frame frame, PathSettings settings, PathData path, uint2 pixel)
{
    if (!frame.contains(pixel))
        return;
    uint slot = frame.indexInRegion(pixel);
    float4 random =
        randomNumbers(frame.indexInImage(pixel), settings.sample, RandomSet.Camera, 0);
    path.origin[slot] = float4(random.xy, 0.0, random.z);
    SceneColor.constant(1.0).store(path.throughput, slot);
    SceneColor.constant(1.0).store(path.ratio, slot);
    SceneColor.constant(0.0).store(path.lightRatio, slot);
    SceneColor.constant(0.0).store(path.radiance, slot);
    path.storeMedium(settings, slot, NO_MEDIUM);
    path.nextPathQueue[path.push(settings.nextQueue())] = slot;
}

SceneColor lightOnRay(
    LightTable lights,
    PathSettings settings,
    PathData path,
    uint slot,
    Ray ray,
    Hit hit,
    Medium<SceneColor> medium,
    SceneColor.Domain domain)
{
    SceneColor light = SceneColor.constant(0.0);
    if (settings.depth > 0 && !settings.uses(BSDF_SAMPLING))
        return light;
    SceneColor ratio = SceneColor.load(path.ratio, slot);
    SceneColor lightRatio = SceneColor.load(path.lightRatio, slot);
    float farthest = hit.isFound ? hit.distance : ray.farthest;
    UniformLights<SceneColor> sampler = { lights };
    for (uint index = 0; index < lights.count; index++)
    {
        LightHit met = sampler.intersect(index, ray.origin, ray.direction);
        bool isVisible = met.distance == FARTHEST
            ? !hit.isFound
            : met.distance >= ray.nearest && beforeLight(met.distance) < farthest;
        if (!met.isFound || !isVisible)
            continue;
        float density = settings.depth > 0 && settings.uses(LIGHT_SAMPLING)
            ? sampler.choicePdf(index, ray.origin)
                * sampler.pdf(index, ray.origin, ray.direction)
            : 0.0;
        float weight = 1.0 / ratio.plus(lightRatio.scaled(density)).mean();
        SceneColor arriving = sampler.emission(index, ray.direction, domain).scaled(weight);
        light = light.plus(arriving.times(medium.transmittance(met.distance)));
    }
    return light;
}

public void intersectStage<K : ICamera, T : ITracer>(
    K camera,
    T tracer,
    SceneData scene,
    Frame frame,
    LightTable lights,
    PathSettings settings,
    PathData path,
    uint thread)
{
    if (thread >= path.counters[settings.queue])
        return;
    uint slot = path.pathQueue[thread];
    float wavelengths = path.origin[slot].w;
    SceneColor.Domain domain = SceneColor.sampleDomain(wavelengths);

    Ray ray;
    Hit hit;
    if (settings.depth == 0)
    {
        ray = firstRay(camera, frame, slot, path.origin[slot].xy);
        hit = tracer.closest(ray);
    }
    else
    {
        ray = { path.origin[slot].xyz, path.direction[slot].xyz, 0.0, FARTHEST };
        hit = tracer.closestAfterLeaving(ray);
    }

    Medium<SceneColor> medium =
        Medium<SceneColor>.load(scene, path.loadMedium(settings, slot), domain);
    SceneColor light = lightOnRay(lights, settings, path, slot, ray, hit, medium, domain);
    SceneColor throughput = SceneColor.load(path.throughput, slot);
    if (hit.isFound)
    {
        hit = awayFromEdges(scene, hit, surfacePoint(scene, hit, ray.direction));
        SurfacePoint point = surfacePoint(scene, hit, ray.direction);
        path.origin[slot] = float4(point.position, wavelengths);
        path.direction[slot] = float4(ray.direction, safeOffset(scene, hit, point));

        Material material = loadMaterial(scene, point.materialSlot);
        float weight = 1.0 / SceneColor.load(path.ratio, slot).mean();
        SceneColor emitted = emission<SceneColor>(material, domain).scaled(weight);
        SceneColor transmittance = medium.transmittance(hit.distance);
        light = light.plus(emitted.times(transmittance));
        if (medium.absorbs())
            throughput.times(transmittance).store(path.throughput, slot);
    }
    path.storeHit(slot, hit);
    path.addRadiance(slot, throughput.times(light));
}

enum Side
{
    Neither,
    Same,
    Other,
}

struct Vertex
{
    float3 position;
    float offset;
    float3 facing;
    float3 normal;
    bool isGlass;
    uint medium;
    uint mediumBehind;

    float3 start(Side side)
    {
        return position + (side == Side.Other ? -offset : offset) * facing;
    }

    Side sideOf(float3 local, float3 world)
    {
        float height = dot(world, facing);
        if (local.z > 0.0 && height > 0.0)
            return Side.Same;
        return isGlass && local.z < 0.0 && height < 0.0 ? Side.Other : Side.Neither;
    }

    uint mediumOn(Side side)
    {
        return side == Side.Other ? mediumBehind : medium;
    }
}

struct LightDirection
{
    uint light;
    LightSample sample;
    float3 incoming;
    float density;
    bool isAccepted;

    static This from(LightTable lights, Vertex vertex, Side side, uint4 random)
    {
        UniformLights<SceneColor> sampler = { lights };
        float3 position = vertex.start(side);
        This result;
        result.light = sampler.choose(position, random.x);
        result.sample = sampler.sample(result.light, position, random);
        result.incoming = toLocal(vertex.normal, result.sample.incoming);
        result.density = sampler.choicePdf(result.light, position) * result.sample.pdf;
        result.isAccepted = result.density > 0.0
            && vertex.sideOf(result.incoming, result.sample.incoming) == side;
        return result;
    }
}

void sampleLight(
    SceneData scene,
    LightTable lights,
    PathSettings settings,
    PathData path,
    uint slot,
    uint pixel,
    Vertex vertex,
    SceneBsdf bsdf,
    SceneColor.Domain domain)
{
    uint4 random = settings.bits(pixel, RandomSet.Light);
    Side side = Side.Same;
    LightDirection found = LightDirection.from(lights, vertex, side, random);
    float sides = 1.0;
    if (vertex.isGlass)
    {
        LightDirection behind = LightDirection.from(lights, vertex, Side.Other, random);
        if (found.isAccepted && behind.isAccepted)
            sides = 2.0;
        if (behind.isAccepted && (!found.isAccepted || random.z < HALF_OF_NUMBERS))
        {
            side = Side.Other;
            found = behind;
        }
    }
    if (!found.isAccepted)
        return;

    LightSample sample = found.sample;
    float3 incoming = found.incoming;
    float density = found.density;
    UniformLights<SceneColor> sampler = { lights };
    SceneColor ratio = SceneColor.load(path.ratio, slot);
    if (!sample.isDelta && settings.uses(BSDF_SAMPLING))
    {
        SceneColor share = bsdf.pdf(incoming).scaled(1.0 / density);
        ratio = ratio.plus(ratio.times(share));
    }
    SceneColor arriving = SceneColor.load(path.throughput, slot)
        .times(bsdf.evaluate(incoming))
        .times(sampler.emission(found.light, sample.incoming, domain))
        .scaled(sides / (density * ratio.mean()));
    Medium<SceneColor> medium =
        Medium<SceneColor>.load(scene, vertex.mediumOn(side), domain);
    arriving = arriving.times(medium.transmittance(sample.distance));
    if (arriving.largest() == 0.0)
        return;
    path.shadowOrigin[slot] = float4(vertex.start(side), beforeLight(sample.distance));
    path.shadowDirection[slot] = float4(sample.incoming, 0.0);
    arriving.store(path.shadowLight, slot);
    path.shadowQueue[path.push(SHADOW_COUNTER)] = slot;
}

void continuePath(
    SceneData scene,
    PathSettings settings,
    PathData path,
    uint slot,
    uint pixel,
    Vertex vertex,
    SceneBsdf bsdf,
    float wavelengths)
{
    SceneColor throughput = SceneColor.load(path.throughput, slot);
    SceneColor ratio = SceneColor.load(path.ratio, slot);
    if (settings.depth >= FIRST_ROULETTE_DEPTH)
    {
        float brightness = throughput.largest() / ratio.mean();
        SceneColor.Domain domain = SceneColor.sampleDomain(wavelengths);
        brightness *= Medium<SceneColor>.load(scene, vertex.medium, domain).squaredIndex;
        float survival = min(LARGEST_SURVIVAL, brightness);
        if (unitNumbers(settings.bits(pixel, RandomSet.Roulette)).x >= survival)
            return;
        throughput = throughput.scaled(1.0 / survival);
    }

    BsdfSample<SceneColor> next =
        bsdf.sample(unitNumbers(settings.bits(pixel, RandomSet.Direction)));
    float3 incoming = toWorld(vertex.normal, next.incoming);
    float density = next.pdf.hero();
    Side side = vertex.sideOf(next.incoming, incoming);
    if (!(density > 0.0) || side == Side.Neither)
        return;
    throughput = throughput.times(next.value).scaled(1.0 / density);
    if (throughput.largest() == 0.0)
        return;
    SceneColor lightRatio = next.isDelta ? SceneColor.constant(0.0) : ratio.scaled(1.0 / density);
    ratio = ratio.times(next.pdf).scaled(1.0 / density);
    if (next.isDispersive)
    {
        throughput = throughput.keepHero();
        ratio = ratio.keepHero();
    }
    if (vertex.isGlass)
    {
        float largest = ratio.largest();
        if (!(largest > 0.0))
            return;
        throughput = throughput.scaled(1.0 / largest);
        ratio = ratio.scaled(1.0 / largest);
        lightRatio = lightRatio.scaled(1.0 / largest);
        path.storeMedium(settings, slot, vertex.mediumOn(side));
    }
    throughput.store(path.throughput, slot);
    ratio.store(path.ratio, slot);
    lightRatio.store(path.lightRatio, slot);
    path.origin[slot] = float4(vertex.start(side), wavelengths);
    path.direction[slot] = float4(incoming, 0.0);
    path.nextPathQueue[path.push(settings.nextQueue())] = slot;
}

public void shadeStage(
    SceneData scene,
    Frame frame,
    LightTable lights,
    SpecularAlbedo albedo,
    PathSettings settings,
    PathData path,
    uint thread)
{
    if (thread >= path.counters[settings.queue])
        return;
    uint slot = path.pathQueue[thread];
    Hit hit = path.loadHit(slot);
    if (!hit.isFound)
        return;
    float4 position = path.origin[slot];
    float4 direction = path.direction[slot];
    SurfacePoint point = surfacePoint(scene, hit, direction.xyz);
    if (all(point.shadingNormal == 0.0))
        return;

    SceneColor.Domain domain = SceneColor.sampleDomain(position.w);
    Material material = loadMaterial(scene, point.materialSlot);
    SceneBsdf bsdf = SceneBsdf.fromSurface(
        surfaceInputs<SceneTexture, SceneColor>(material, point, domain),
        albedo,
        toLocal(point.shadingNormal, -direction.xyz));
    Vertex vertex;
    vertex.facing = point.isFront ? point.geometricNormal : -point.geometricNormal;
    vertex.position = position.xyz;
    vertex.offset = direction.w;
    vertex.normal = point.shadingNormal;
    vertex.isGlass = material.isGlass();
    vertex.medium = path.loadMedium(settings, slot);
    vertex.mediumBehind =
        point.isFront ? scene.materialIndices[point.materialSlot] + 1 : NO_MEDIUM;
    uint pixel = frame.indexInImage(pixelOfSlot(frame, slot));

    if (lights.count > 0 && settings.uses(LIGHT_SAMPLING))
        sampleLight(scene, lights, settings, path, slot, pixel, vertex, bsdf, domain);

    continuePath(scene, settings, path, slot, pixel, vertex, bsdf, position.w);
}

public void shadowStage<T : ITracer>(T tracer, PathData path, uint thread)
{
    if (thread >= path.counters[SHADOW_COUNTER])
        return;
    uint slot = path.shadowQueue[thread];
    float4 origin = path.shadowOrigin[slot];
    Ray ray = { origin.xyz, path.shadowDirection[slot].xyz, 0.0, origin.w };
    if (!tracer.isOccludedAfterLeaving(ray))
        path.addRadiance(slot, SceneColor.load(path.shadowLight, slot));
}

public void accumulateStage(Frame frame, PathData path, Film film, uint2 pixel)
{
    if (!frame.contains(pixel))
        return;
    uint slot = frame.indexInRegion(pixel);
    SceneColor.Domain domain = SceneColor.sampleDomain(path.origin[slot].w);
    SceneColor radiance = SceneColor.load(path.radiance, slot);
    accumulate(film, slot, SceneColor.toWorkingRgb(radiance, domain));
}
