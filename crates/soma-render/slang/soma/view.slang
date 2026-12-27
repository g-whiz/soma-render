import soma.camera;
import soma.film;
import soma.material;
import soma.offset;
import soma.random;
import soma.scene;
import soma.texture;
import soma.tracer;

static const float TWO_PI = 6.28318530717958647692;
static const float HALF_LINE_WIDTH = 0.5;
static const float LINE_SHADE = 0.15;
static const float3 COLOR_WITHOUT_IDENTIFIER = float3(0.8);

public enum View : uint
{
    Solid = 0,
    Wireframe = 1,
    WireframeOverSolid = 2,
    Occlusion = 3,
}

public enum SolidColoring : uint
{
    Material = 0,
    Object = 1,
    Random = 2,
    Texture = 3,
}

public struct ViewSettings
{
    public View view;
    public SolidColoring coloring;
    public float occlusionDistance;
    public uint sample;
    public uint seed;
    public float3 lights[3];
    public uint3 identifierSteps;
    public float4 identifierRanges;
}

float3 colorOfIdentifier(ViewSettings settings, uint identifier)
{
    if (identifier == 0)
        return COLOR_WITHOUT_IDENTIFIER;
    float3 fractions = float3(identifier * settings.identifierSteps) / 4294967296.0;
    float2 saturationRange = settings.identifierRanges.xy;
    float2 brightnessRange = settings.identifierRanges.zw;
    float saturation = saturationRange.x + saturationRange.y * fractions.y;
    float brightness = brightnessRange.x + brightnessRange.y * fractions.z;
    float3 ramp = fmod(6.0 * fractions.x + float3(5.0, 3.0, 1.0), 6.0);
    return brightness * (1.0 - saturation * saturate(min(ramp, 4.0 - ramp)));
}

float3 solidColor<T : ITexture>(ViewSettings settings, SceneData scene, SurfacePoint point)
{
    switch (settings.coloring)
    {
    case SolidColoring.Material:
        return colorOfIdentifier(settings, point.material);
    case SolidColoring.Object:
        return colorOfIdentifier(settings, point.object);
    case SolidColoring.Random:
        return colorOfIdentifier(settings, point.instance);
    default:
        return baseColor<T>(loadMaterial(scene, point.materialSlot), point);
    }
}

float3 solid<T : ITexture>(ViewSettings settings, SceneData scene, SurfacePoint point)
{
    float light = 0.0;
    for (uint index = 0; index < 3; index++)
        light += max(dot(point.shadingNormal, settings.lights[index]), 0.0);
    return light * solidColor<T>(settings, scene, point);
}

float pixelsToEdge(PinholeCamera camera, float2 filmPosition, float3 start, float3 edge)
{
    float3 normal = cross(unitVector(start), unitVector(edge));
    float3 direction = camera.corner + filmPosition.x * camera.right + filmPosition.y * camera.down;
    float2 change = float2(dot(camera.right, normal), dot(camera.down, normal));
    float steepness = length(change);
    return steepness > 0.0 ? abs(dot(direction, normal)) / steepness : HALF_LINE_WIDTH;
}

bool isOnEdge(PinholeCamera camera, float2 filmPosition, TriangleCorners triangle)
{
    for (uint corner = 0; corner < 3; corner++)
    {
        float distance =
            pixelsToEdge(camera, filmPosition, triangle.points[corner], triangle.edges[corner]);
        if (distance < HALF_LINE_WIDTH)
            return true;
    }
    return false;
}

float3 directionAround(float3 normal, float2 random)
{
    float side = normal.z < 0.0 ? -1.0 : 1.0;
    float a = -1.0 / (side + normal.z);
    float b = normal.x * normal.y * a;
    float3 across = float3(1.0 + side * normal.x * normal.x * a, side * b, -side * normal.x);
    float3 along = float3(b, side + normal.y * normal.y * a, -normal.y);
    float radius = sqrt(random.x);
    float angle = TWO_PI * random.y;
    return normalize(
        radius * cos(angle) * across + radius * sin(angle) * along + sqrt(1.0 - random.x) * normal);
}

float visibility(SceneData scene, Hit hit, SurfacePoint point, float distance, float2 random)
{
    if (all(point.shadingNormal == 0.0))
        return 1.0;
    Ray ray;
    ray.origin = leaveSurface(scene, hit, point, point.isFront);
    ray.direction = directionAround(point.shadingNormal, random);
    ray.nearest = 0.0;
    ray.farthest = distance;
    return isOccludedAfterLeaving(scene, ray) ? 0.0 : 1.0;
}

float3 viewSample<T : ITexture>(SceneData scene, Frame frame, ViewSettings settings, uint2 pixel)
{
    uint index = frame.indexInImage(pixel);
    float4 random = randomNumbers(index, settings.sample, RandomDimension.Camera, settings.seed);
    float2 filmPosition = float2(frame.imagePixel(pixel)) + random.xy;
    Ray ray = cameraRay(frame.camera, filmPosition);
    Hit hit = closestHit(scene, ray);
    if (!hit.isFound)
        return float3(0.0);

    SurfacePoint point = surfacePoint(scene, hit, ray.direction);
    switch (settings.view)
    {
    case View.Solid:
        return solid<T>(settings, scene, point);
    case View.Wireframe:
        return isOnEdge(frame.camera, filmPosition, triangleCorners(scene, hit)) ? 1.0 : 0.0;
    case View.WireframeOverSolid:
        return (isOnEdge(frame.camera, filmPosition, triangleCorners(scene, hit)) ? LINE_SHADE : 1.0)
            * solid<T>(settings, scene, point);
    default:
        random = randomNumbers(index, settings.sample, RandomDimension.Direction, settings.seed);
        return visibility(scene, hit, point, settings.occlusionDistance, random.xy);
    }
}

public void addViewSample<T : ITexture>(
    SceneData scene, Frame frame, ViewSettings settings, Film film, uint2 pixel)
{
    if (!frame.contains(pixel))
        return;
    float3 sample = viewSample<T>(scene, frame, settings, pixel);
    accumulate(film, frame.indexInRegion(pixel), sample);
}
