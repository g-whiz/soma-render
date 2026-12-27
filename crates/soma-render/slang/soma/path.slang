import soma.constants;
import soma.direction;
import soma.material;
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

public struct PathSettings
{
    public uint sample;
    public uint seed;
    public uint depth;
    public uint queue;
    public uint techniques;
    public uint groupsAcross;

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

    uint4 cameraBits(uint pixel)
    {
        return randomBits(pixel, sample, 0, seed);
    }

    uint4 bits(uint pixel, PathDimension dimension)
    {
        return randomBits(pixel, sample, 1 + 4 * depth + uint(dimension), seed);
    }
}

enum PathDimension : uint
{
    Bsdf = 0,
    LightChoice = 1,
    Light = 2,
    Roulette = 3,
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

Ray firstRay<K : ICamera>(K camera, Frame frame, PathSettings settings, uint slot)
{
    uint2 pixel = pixelOfSlot(frame, slot);
    float2 place = unitNumbers(settings.cameraBits(frame.indexInImage(pixel))).xy;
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
    float wavelengths = unitNumbers(settings.cameraBits(frame.indexInImage(pixel))).z;
    path.origin[slot] = float4(float3(0.0), wavelengths);
    SceneColor.constant(1.0).store(path.throughput, slot);
    SceneColor.constant(1.0).store(path.ratio, slot);
    SceneColor.constant(0.0).store(path.lightRatio, slot);
    SceneColor.constant(0.0).store(path.radiance, slot);
    path.nextPathQueue[path.push(settings.nextQueue())] = slot;
}

SceneColor lightOnRay(
    LightTable lights,
    PathSettings settings,
    PathData path,
    uint slot,
    Ray ray,
    Hit hit,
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
        light = light.plus(sampler.emission(index, ray.direction, domain).scaled(weight));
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
        ray = firstRay(camera, frame, settings, slot);
        hit = tracer.closest(ray);
    }
    else
    {
        ray = { path.origin[slot].xyz, path.direction[slot].xyz, 0.0, FARTHEST };
        hit = tracer.closestAfterLeaving(ray);
    }

    SceneColor light = lightOnRay(lights, settings, path, slot, ray, hit, domain);
    if (hit.isFound)
    {
        hit = awayFromEdges(scene, hit, surfacePoint(scene, hit, ray.direction));
        SurfacePoint point = surfacePoint(scene, hit, ray.direction);
        path.origin[slot] = float4(point.position, wavelengths);
        path.direction[slot] = float4(ray.direction, safeOffset(scene, hit, point));

        Material material = loadMaterial(scene, point.materialSlot);
        float weight = 1.0 / SceneColor.load(path.ratio, slot).mean();
        light = light.plus(emission<SceneColor>(material, domain).scaled(weight));
    }
    path.storeHit(slot, hit);
    path.addRadiance(slot, SceneColor.load(path.throughput, slot).times(light));
}

struct Vertex
{
    float3 start;
    float3 facing;
    float3 normal;

    bool isScattered(float3 local, float3 world)
    {
        return local.z > 0.0 && dot(world, facing) > 0.0;
    }
}

void sampleLight(
    LightTable lights,
    PathSettings settings,
    PathData path,
    uint slot,
    uint pixel,
    Vertex vertex,
    SceneBsdf bsdf,
    SceneColor.Domain domain)
{
    UniformLights<SceneColor> sampler = { lights };
    uint light = sampler.choose(vertex.start, settings.bits(pixel, PathDimension.LightChoice).x);
    LightSample sample =
        sampler.sample(light, vertex.start, settings.bits(pixel, PathDimension.Light));
    float density = sampler.choicePdf(light, vertex.start) * sample.pdf;
    float3 incoming = toLocal(vertex.normal, sample.incoming);
    if (!(density > 0.0) || !vertex.isScattered(incoming, sample.incoming))
        return;

    SceneColor ratio = SceneColor.load(path.ratio, slot);
    if (!sample.isDelta && settings.uses(BSDF_SAMPLING))
    {
        SceneColor share = bsdf.pdf(incoming).scaled(1.0 / density);
        ratio = ratio.plus(ratio.times(share));
    }
    SceneColor arriving = SceneColor.load(path.throughput, slot)
        .times(bsdf.evaluate(incoming))
        .times(sampler.emission(light, sample.incoming, domain))
        .scaled(1.0 / (density * ratio.mean()));
    if (arriving.largest() == 0.0)
        return;
    path.shadowOrigin[slot] = float4(vertex.start, beforeLight(sample.distance));
    path.shadowDirection[slot] = float4(sample.incoming, 0.0);
    arriving.store(path.shadowLight, slot);
    path.shadowQueue[path.push(SHADOW_COUNTER)] = slot;
}

void continuePath(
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
        float survival = min(LARGEST_SURVIVAL, throughput.largest() / ratio.mean());
        if (unitNumbers(settings.bits(pixel, PathDimension.Roulette)).x >= survival)
            return;
        throughput = throughput.scaled(1.0 / survival);
    }

    BsdfSample<SceneColor> next =
        bsdf.sample(unitNumbers(settings.bits(pixel, PathDimension.Bsdf)));
    float3 incoming = toWorld(vertex.normal, next.incoming);
    float density = next.pdf.hero();
    if (!(density > 0.0) || !vertex.isScattered(next.incoming, incoming))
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
    throughput.store(path.throughput, slot);
    ratio.store(path.ratio, slot);
    lightRatio.store(path.lightRatio, slot);
    path.origin[slot] = float4(vertex.start, wavelengths);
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
    vertex.start = position.xyz + direction.w * vertex.facing;
    vertex.normal = point.shadingNormal;
    uint pixel = frame.indexInImage(pixelOfSlot(frame, slot));

    if (lights.count > 0 && settings.uses(LIGHT_SAMPLING))
        sampleLight(lights, settings, path, slot, pixel, vertex, bsdf, domain);

    continuePath(settings, path, slot, pixel, vertex, bsdf, position.w);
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
